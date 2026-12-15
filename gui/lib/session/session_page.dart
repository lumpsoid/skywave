import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/session/agent_pickers.dart';
import 'package:skywave_gui/session/app_screen_holder.dart';
import 'package:skywave_gui/session/app_screen_view.dart';
import 'package:skywave_gui/session/approval_panel.dart';
import 'package:skywave_gui/session/question_panel.dart';
import 'package:skywave_gui/session/background_work.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/context_picker.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/sessions/create_dialog.dart';
import 'package:skywave_gui/sessions/rename_dialog.dart';
import 'package:skywave_gui/session/search_bar.dart';
import 'package:skywave_gui/session/search_holder.dart';
import 'package:skywave_gui/session/session_panel.dart';
import 'package:skywave_gui/session/shell_holder.dart';
import 'package:skywave_gui/session/shell_view.dart';
import 'package:skywave_gui/session/status_line.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/session/timeline_view.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The open session: its header and status line, a bar under them while
/// the agent works, the search bar while a search is open, the timeline,
/// the approval it waits on, and the composer; the rename prompt over it
/// while open. In shell mode the shell runs take the timeline's place, and
/// with the app screen open its view does. A tap on the title opens the
/// session panel ([SessionPanel]): a sheet, or beside the page on a window
/// wide enough, where a header button shows and hides it.
///
/// Desktop keys, as in the TUI: Ctrl+X interrupts (unless text is
/// selected: then it cuts; in shell mode it stops the shell), Ctrl+F
/// searches, Ctrl+Shift+A approves and Ctrl+Shift+D denies the approval
/// on screen (or declines the question), PgUp/PgDn scroll, Esc closes the
/// search, leaves the composer, or goes back.
class SessionPage extends StatefulWidget {
  const SessionPage({
    required this.screen,
    required this.timeline,
    required this.send,
    this.shell,
    this.appScreen,
    this.search,
    super.key,
  });

  final SessionScreen screen;
  final TimelineHolder timeline;
  final SendIntent send;

  /// The app's shell holder; without one the page keeps its own.
  final ShellHolder? shell;

  /// The app's app-screen holder; without one the page keeps its own.
  final AppScreenHolder? appScreen;

  /// The app's search holder; without one the page has no search.
  final SearchHolder? search;

  @override
  State<SessionPage> createState() => _SessionPageState();
}

class _SessionPageState extends State<SessionPage> {
  final _timelineView = GlobalKey<TimelineViewState>();
  final _composerFocus = FocusNode(debugLabel: 'composer');
  final _searchFocus = FocusNode(debugLabel: 'search');
  SearchHolder? _ownSearch;

  /// The search holder this page listens to, and whether its search was open
  /// at the last change.
  SearchHolder? _listened;
  bool _searchOpen = false;
  ShellHolder? _ownShell;
  AppScreenHolder? _ownAppScreen;

  SearchHolder get _search => widget.search ?? (_ownSearch ??= SearchHolder());

  ShellHolder get _shellRuns => widget.shell ?? (_ownShell ??= ShellHolder());

  AppScreenHolder get _appScreenHolder =>
      widget.appScreen ?? (_ownAppScreen ??= AppScreenHolder());

  SessionScreen get _screen => widget.screen;

  bool get _shell => _screen.composer.mode == ComposerModeView.shell;

  /// Whether the app screen is shown: Rust has it open, of this session.
  bool get _appScreenOpen {
    final update = _appScreenHolder.update;
    return update?.open == true && update?.sessionId == _screen.sessionId;
  }

  /// The screen for the session panel's sheet, which stays open across
  /// updates.
  late final _work = ValueNotifier<SessionScreen>(widget.screen);

  /// Whether the session panel shows beside the page, on a window it fits
  /// beside. Held here only: each session page opens with it shown.
  bool _panelOpen = true;

  @override
  void initState() {
    super.initState();
    _listenToSearch();
    // The hub sends the session with its open search: it is open at mount.
    if (_searchOpen) _focusTimelineAfterFrame();
  }

  /// Listens to the search this page shows, as it is now: a search that
  /// opens hands the keyboard to the timeline, for n/N.
  void _listenToSearch() {
    final search = _search;
    if (identical(search, _listened)) return;
    _listened?.removeListener(_onSearchChanged);
    _listened = search;
    _searchOpen = search.search?.open ?? false;
    search.addListener(_onSearchChanged);
  }

  void _onSearchChanged() {
    final open = _search.search?.open ?? false;
    if (open == _searchOpen) return;
    _searchOpen = open;
    if (open) _focusTimelineAfterFrame();
  }

  /// Hands the keyboard to the timeline after the frame: the bar that just
  /// opened is in the tree then.
  void _focusTimelineAfterFrame() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _timelineView.currentState?.focusNode.requestFocus();
    });
  }

  @override
  void didUpdateWidget(SessionPage oldWidget) {
    super.didUpdateWidget(oldWidget);
    _listenToSearch();
    // After the frame: the sheet rebuilds from this, not during our build.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _work.value = widget.screen;
    });
    _announceRefusals(oldWidget.screen);
  }

  /// What the agent or server refused, in words, for each thing this page
  /// asks of it: an interrupt, a mode, a model, the safety check.
  static List<String?> _refusalsOf(SessionScreen screen) => [
    if (screen.interruptRefusal case final refusal?)
      'Interrupt failed: $refusal'
    else
      null,
    screen.agent.modeRefusal,
    screen.agent.modelRefusal,
    screen.safetyCheck.refusal,
  ];

  /// Says each refusal that arrived since [before] once, in a snack bar;
  /// its control keeps it afterwards. Those already there when the page
  /// opened, or another session was shown, were not news here.
  void _announceRefusals(SessionScreen before) {
    if (before.sessionId != _screen.sessionId) return;
    // A page kept under a subagent's is the same session's: the top one
    // says it.
    if (!(ModalRoute.isCurrentOf(context) ?? true)) return;
    final was = _refusalsOf(before);
    final now = _refusalsOf(_screen);
    final news = [
      for (var i = 0; i < now.length; i++)
        if (now[i] case final refusal? when refusal != was[i]) refusal,
    ];
    if (news.isEmpty) return;
    // Not mid-build: the messenger above rebuilds to show it.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final messenger = ScaffoldMessenger.maybeOf(context);
      for (final refusal in news) {
        messenger?.showSnackBar(
          SnackBar(content: Text(refusal), showCloseIcon: true),
        );
      }
    });
  }

  @override
  void dispose() {
    _composerFocus.dispose();
    _searchFocus.dispose();
    _listened?.removeListener(_onSearchChanged);
    _ownSearch?.dispose();
    _ownShell?.dispose();
    _ownAppScreen?.dispose();
    _work.dispose();
    super.dispose();
  }

  /// Runs [go], after a confirmation naming what it ends when the agent has
  /// background work an action that stops it would end or pause.
  Future<void> _stopping(
    String Function(StopHeadings) heading,
    String action,
    VoidCallback go,
  ) async {
    if (_screen.stopWarning case final warning?) {
      final ok = await confirmStop(
        context,
        heading: heading(_screen.stopHeadings),
        warning: warning,
        action: action,
      );
      if (!ok || !mounted) return;
    }
    go();
  }

  /// Stops the task of the subagent shown, once confirmed.
  Future<void> _stopSubagent(SubagentHeaderView subagent, String task) async {
    final ok = await confirmStop(
      context,
      heading: _screen.stopHeadings.stopTask,
      warning: subagent.title,
      action: 'Stop subagent',
    );
    if (!ok || !mounted) return;
    widget.send.act(
      ActionIntentStopTask(sessionId: _screen.sessionId, taskId: task),
    );
  }

  /// Interrupts the agent's turn, if it has one and no interrupt from
  /// here is already on its way.
  void _interrupt() {
    if (!_screen.canInterrupt || _screen.interruptBusy) return;
    widget.send.act(ActionIntentInterrupt(sessionId: _screen.sessionId));
  }

  /// The session panel over [screen]; [onLeave] closes its sheet. On a
  /// phone it also holds the view controls the header has no room for.
  Widget _panel(SessionScreen screen, {VoidCallback? onLeave}) {
    return SessionPanel(
      screen: screen,
      send: widget.send,
      stopping: _stopping,
      // The page's context: a sheet's is gone once it closes.
      onPickContext: () => pickContext(context, screen, widget.send),
      onPickSafetyCheck: () => pickSafetyCheck(context, screen, widget.send),
      viewControls: isCompact(context),
      onLeave: onLeave,
    );
  }

  /// Opens the session panel: beside the page where it fits, else as a
  /// sheet that follows the screen while open.
  void _openPanel() {
    if (fitsSidePanel(context)) {
      setState(() => _panelOpen = true);
      return;
    }
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheet) => SafeArea(
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(sheet).height * 0.85,
          ),
          child: ValueListenableBuilder<SessionScreen>(
            valueListenable: _work,
            builder: (_, screen, _) =>
                _panel(screen, onLeave: () => Navigator.of(sheet).pop()),
          ),
        ),
      ),
    );
  }

  /// Opens the search page, scoped to this session.
  void _openSearch() =>
      widget.send.act(ActionIntentOpenSearch(sessionId: _screen.sessionId));

  /// Reveals the call an approval gates, expanded.
  void _showCall(String key) {
    _timelineView.currentState?.reveal(key);
    final index = widget.timeline.indexOf(key);
    if (index < 0) return;
    final row = widget.timeline.rows[index];
    if (row.expandable && !row.expanded) {
      widget.send(GuiIntentExpandItem(key: key));
    }
  }

  /// Text is selected in the focused field: Ctrl+X cuts it there.
  bool get _textSelected {
    final focused = FocusManager.instance.primaryFocus?.context;
    final editable = focused?.findAncestorStateOfType<EditableTextState>();
    final selection = editable?.textEditingValue.selection;
    return selection != null && selection.isValid && !selection.isCollapsed;
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final keyboard = HardwareKeyboard.instance;
    final ctrl = keyboard.isControlPressed;
    final key = event.logicalKey;
    if (ctrl &&
        keyboard.isShiftPressed &&
        (key == LogicalKeyboardKey.keyA || key == LogicalKeyboardKey.keyD)) {
      // The key down only: a held key's repeats would answer again.
      if (event is KeyDownEvent) {
        _answer(approve: key == LogicalKeyboardKey.keyA);
      }
      return KeyEventResult.handled;
    }
    final timeline = _timelineView.currentState;
    if (ctrl && key == LogicalKeyboardKey.keyX) {
      if (_textSelected) return KeyEventResult.ignored;
      if (_shell) {
        widget.send(GuiIntentStopShell(sessionId: _screen.sessionId));
      } else {
        _interrupt();
      }
      return KeyEventResult.handled;
    }
    // The timeline's: the run list has neither search nor pages.
    if (_shell &&
        ((ctrl && key == LogicalKeyboardKey.keyF) ||
            key == LogicalKeyboardKey.pageUp ||
            key == LogicalKeyboardKey.pageDown)) {
      return KeyEventResult.ignored;
    }
    if (ctrl && key == LogicalKeyboardKey.keyF) {
      _openSearch();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.pageUp ||
        key == LogicalKeyboardKey.pageDown) {
      timeline?.page(older: key == LogicalKeyboardKey.pageUp);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.escape) {
      final search = _search.search;
      if (search != null && search.open) {
        widget.send(const GuiIntentSearchClose());
      } else if (_composerFocus.hasFocus) {
        timeline?.focusNode.requestFocus();
      } else {
        widget.send.act(const ActionIntentBack());
      }
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// Ctrl+Shift+A approves and Ctrl+Shift+D denies the approval on
  /// screen; with none, Ctrl+Shift+D declines the question. Core drops a
  /// second answer to the same approval.
  void _answer({required bool approve}) {
    final screen = _screen;
    if (screen.approval case final approval? when approval.canAnswer) {
      widget.send.act(
        ActionIntentResolveApproval(
          approvalId: approval.approvalId,
          decision: approve ? DecisionView.approve : DecisionView.deny,
        ),
      );
      return;
    }
    if (approve) return;
    if (screen.question case final question? when question.canAnswer) {
      widget.send.act(
        ActionIntentResolveApproval(
          approvalId: question.approvalId,
          decision: DecisionView.deny,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final screen = _screen;
    final theme = Theme.of(context);
    final renamePrompt = screen.renamePrompt;
    final compact = isCompact(context);
    final side = fitsSidePanel(context);
    void toggleConversationOnly() =>
        widget.send(const GuiIntentToggleConversationOnly());

    final page = Scaffold(
      appBar: AppBar(
        // The header's content keeps to the timeline's column.
        automaticallyImplyLeading: false,
        titleSpacing: 0,
        toolbarHeight: _Title.heightOf(context),
        title: _Column(
          child: Row(
            children: [
              const SizedBox(width: 4),
              BackButton(
                onPressed: () => widget.send.act(const ActionIntentBack()),
              ),
              const SizedBox(width: 4),
              Expanded(
                child: InkWell(
                  key: const Key('session-title'),
                  borderRadius: BorderRadius.circular(8),
                  onTap: _openPanel,
                  child: _Title(
                    screen: screen,
                    compact: compact,
                    send: widget.send,
                  ),
                ),
              ),
              if (screen.subagent case final subagent?)
                if (subagent.taskId case final task?)
                  IconButton(
                    tooltip: 'Stop this subagent',
                    onPressed: () => _stopSubagent(subagent, task),
                    icon: Icon(
                      Icons.stop_circle_outlined,
                      color: theme.colorScheme.error,
                    ),
                  ),
              if (!compact) ...[
                // The button itself says the mode is on: filled, in
                // the accent colour, as a pressed toggle.
                IconButton(
                  tooltip: screen.conversationOnly
                      ? 'Conversation only is on: show tool calls'
                      : 'Conversation only: hide tool calls',
                  isSelected: screen.conversationOnly,
                  style: screen.conversationOnly
                      ? IconButton.styleFrom(
                          backgroundColor: theme.colorScheme.primary,
                          foregroundColor: theme.colorScheme.onPrimary,
                        )
                      : null,
                  onPressed: toggleConversationOnly,
                  icon: const Icon(Icons.forum_outlined),
                  selectedIcon: const Icon(Icons.forum),
                ),
                // A subagent's view spends its room on its own
                // controls; the switch is reached on the session's page.
                if (screen.subagent == null)
                  IconButton(
                    tooltip: screen.safetyCheck.on
                        ? 'Safety check is on'
                        : 'Safety check',
                    isSelected: screen.safetyCheck.on,
                    style: screen.safetyCheck.on
                        ? IconButton.styleFrom(
                            backgroundColor: theme.colorScheme.primary,
                            foregroundColor: theme.colorScheme.onPrimary,
                          )
                        : null,
                    onPressed: () =>
                        pickSafetyCheck(context, screen, widget.send),
                    icon: const Icon(Icons.health_and_safety_outlined),
                    selectedIcon: const Icon(Icons.health_and_safety),
                  ),
                IconButton(
                  tooltip: 'Search (Ctrl+F)',
                  onPressed: _openSearch,
                  icon: const Icon(Icons.search),
                ),
              ],
              ApprovalsButton(send: widget.send),
              _InterruptButton(screen: screen, onPressed: _interrupt),
              if (side)
                IconButton(
                  tooltip: 'Session panel',
                  isSelected: _panelOpen,
                  onPressed: () => setState(() => _panelOpen = !_panelOpen),
                  icon: const Icon(Icons.view_sidebar_outlined),
                  selectedIcon: const Icon(Icons.view_sidebar),
                ),
              const SizedBox(width: 4),
            ],
          ),
        ),
        flexibleSpace: const LinkProgress(),
        bottom: PreferredSize(
          preferredSize: Size.fromHeight(StatusLine.heightOf(context)),
          child: _Column(
            child: StatusLine(screen: screen, send: widget.send),
          ),
        ),
      ),
      body: Column(
        children: [
          if (screen.archivedLabel case final archived?)
            Material(
              color: theme.colorScheme.secondaryContainer,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 6,
                ),
                child: Row(
                  children: [
                    Icon(
                      Icons.inventory_2_outlined,
                      size: 16,
                      color: theme.colorScheme.onSecondaryContainer,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        archived,
                        style: theme.textTheme.labelMedium?.copyWith(
                          color: theme.colorScheme.onSecondaryContainer,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          if (screen.viewingHint case final hint?)
            Material(
              color: theme.colorScheme.tertiaryContainer,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 2,
                ),
                child: Row(
                  children: [
                    Icon(
                      Icons.visibility_outlined,
                      size: 16,
                      color: theme.colorScheme.onTertiaryContainer,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        hint,
                        style: theme.textTheme.labelMedium?.copyWith(
                          color: theme.colorScheme.onTertiaryContainer,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ListenableBuilder(
            listenable: _search,
            builder: (context, _) {
              final search = _search.search;
              if (search == null || !search.open) {
                return const SizedBox.shrink();
              }
              return SessionSearchBar(
                search: search,
                send: widget.send,
                focusNode: _searchFocus,
                onEdit: _openSearch,
              );
            },
          ),
          Expanded(
            child: _TimelineAndPanels(
              // Rebuilt as the app screen opens and closes.
              timeline: ListenableBuilder(
                listenable: _appScreenHolder,
                builder: (context, _) => _appScreenOpen
                    ? AppScreenView(
                        sessionId: screen.sessionId,
                        holder: _appScreenHolder,
                        send: widget.send,
                      )
                    : _shell
                    ? ShellView(
                        sessionId: screen.sessionId,
                        shell: _shellRuns,
                        send: widget.send,
                      )
                    : TimelineView(
                        key: _timelineView,
                        sessionId: screen.sessionId,
                        timeline: widget.timeline,
                        search: _search,
                        send: widget.send,
                      ),
              ),
              panels: [
                if (screen.question case final question?)
                  QuestionPanelView(
                    question: question,
                    send: widget.send,
                    onShowCall: question.callKey == null
                        ? null
                        : () => _showCall(question.callKey!),
                    // Ctrl+Shift+D goes to the approval when it can
                    // be answered; otherwise it declines the question.
                    shortcuts: screen.approval?.canAnswer != true,
                  ),
                if (screen.approval case final approval?)
                  ApprovalPanelView(
                    approval: approval,
                    sessionId: screen.sessionId,
                    send: widget.send,
                    onShowCall: approval.gatedKey == null
                        ? null
                        : () => _showCall(approval.gatedKey!),
                    shortcuts: true,
                  ),
              ],
            ),
          ),
          ColoredBox(
            color: theme.colorScheme.surfaceContainer,
            child: _Column(
              child: Composer(
                sessionId: screen.sessionId,
                composer: screen.composer,
                send: widget.send,
                snippets: screen.snippets,
                focusNode: _composerFocus,
              ),
            ),
          ),
        ],
      ),
      backgroundColor: theme.colorScheme.surface,
    );

    return Stack(
      children: [
        Focus(
          onKeyEvent: _onKey,
          child: Row(
            children: [
              Expanded(child: page),
              if (side && _panelOpen)
                Container(
                  key: const Key('session-panel-side'),
                  width: sessionPanelWidth,
                  decoration: BoxDecoration(
                    color: theme.colorScheme.surfaceContainerLow,
                    border: Border(
                      left: BorderSide(color: theme.colorScheme.outlineVariant),
                    ),
                  ),
                  child: Material(
                    type: MaterialType.transparency,
                    child: SafeArea(left: false, child: _panel(screen)),
                  ),
                ),
            ],
          ),
        ),
        if (renamePrompt != null)
          Positioned.fill(
            child: RenameDialog(
              key: ValueKey(renamePrompt.sessionId),
              prompt: renamePrompt,
              send: widget.send,
            ),
          ),
        if (screen.create case final create?)
          Positioned.fill(
            child: CreateDialog(prompt: create, send: widget.send),
          ),
      ],
    );
  }
}

/// Interrupts the agent's turn: off while there is none, the hand under
/// an hourglass while the interrupt is on its way (still, not a spinner:
/// offline it can wait for as long as the link is down), the error colour
/// with the reason as its tooltip when it failed and the agent still works.
class _InterruptButton extends StatelessWidget {
  const _InterruptButton({required this.screen, required this.onPressed});

  final SessionScreen screen;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    if (screen.interruptBusy) {
      final warning = SkyColors.of(context).warning;
      return IconButton(
        tooltip: 'Interrupting…',
        onPressed: null,
        icon: Badge(
          backgroundColor: Colors.transparent,
          padding: EdgeInsets.zero,
          offset: const Offset(6, -6),
          label: Icon(Icons.hourglass_top, size: 14, color: warning),
          child: const Icon(Icons.pan_tool_outlined),
        ),
      );
    }
    final refusal = screen.interruptRefusal;
    return IconButton(
      tooltip: refusal == null
          ? 'Interrupt (Ctrl+X)'
          : 'Interrupt failed: $refusal',
      onPressed: screen.canInterrupt ? onPressed : null,
      icon: refusal == null
          ? const Icon(Icons.pan_tool_outlined)
          : Icon(Icons.pan_tool, color: Theme.of(context).colorScheme.error),
    );
  }
}

/// The timeline over the panels the agent is blocked on. Each panel is as
/// tall as it needs, up to an equal share with the timeline: with the
/// keyboard up it shrinks and scrolls instead of overflowing. The timeline
/// takes the rest. A `Flexible` panel would not give back what it leaves
/// of its share, and that height would gape under the composer.
class _TimelineAndPanels extends StatelessWidget {
  const _TimelineAndPanels({required this.timeline, required this.panels});

  final Widget timeline;
  final List<Widget> panels;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final share = constraints.maxHeight / (panels.length + 1);
        return Column(
          children: [
            Expanded(child: timeline),
            for (final panel in panels)
              ConstrainedBox(
                constraints: BoxConstraints(maxHeight: share),
                child: _Column(child: panel),
              ),
          ],
        );
      },
    );
  }
}

/// The timeline's column width, for what sits over and under it.
class _Column extends StatelessWidget {
  const _Column({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    // heightFactor: as tall as the child, even under a bounded height.
    return Center(
      heightFactor: 1,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: timelineMaxWidth),
        child: child,
      ),
    );
  }
}

/// The header's title: the session's name with its rename on the way,
/// then the workdir, or the link's status line while the link is on its
/// way back; in a subagent's view, the subagent's title with how it
/// stands, then where it is (`work › outer`). The agent's state is on the
/// status line.
class _Title extends StatelessWidget {
  const _Title({
    required this.screen,
    required this.compact,
    required this.send,
  });

  final SessionScreen screen;

  /// Under the title the workdir's last component, not its path: the
  /// session panel shows the path whole.
  final bool compact;

  /// For the link's status line.
  final SendIntent send;

  /// The toolbar's height: the standard one, or taller when the text
  /// scale makes the title's two lines and a margin (8) need more.
  static double heightOf(BuildContext context) =>
      LinkTitle.heightFor(context, Theme.of(context).textTheme.titleMedium!);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final rename = screen.rename;
    final sub = theme.textTheme.labelMedium?.copyWith(color: colors.muted);
    final subagent = screen.subagent;
    final under =
        subagent?.trail ?? (compact ? screen.workdirName : screen.workdir);
    return LinkTitle(
      send: send,
      subtitle: under == null
          ? null
          : Text(
              under,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: sub,
            ),
      title: Row(
        children: [
          Flexible(
            child: Text(
              subagent?.title ?? screen.title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.titleMedium,
            ),
          ),
          if (subagent != null) ...[
            const SizedBox(width: 8),
            StateBadge(
              label: subagent.statusLabel,
              color: colors.tool(
                subagent.live ? ToolState.running : ToolState.done,
              ),
            ),
          ] else if (screen.renameLabel case final label?) ...[
            const SizedBox(width: 8),
            StateBadge(
              label: label,
              color: rename == null
                  ? colors.muted
                  : colors.outgoing(rename.state),
            ),
          ],
        ],
      ),
    );
  }
}
