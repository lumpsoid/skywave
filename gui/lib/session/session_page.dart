import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/session/agent_pickers.dart';
import 'package:skywave_gui/session/agent_settings.dart';
import 'package:skywave_gui/session/app_screen_view.dart';
import 'package:skywave_gui/session/ask_strip.dart';
import 'package:skywave_gui/session/background_work.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/context_picker.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/now_strip.dart';
import 'package:skywave_gui/session/pick_rule.dart';
import 'package:skywave_gui/session/reader_page.dart';
import 'package:skywave_gui/sessions/create_dialog.dart';
import 'package:skywave_gui/sessions/rename_dialog.dart';
import 'package:skywave_gui/session/search_bar.dart';
import 'package:skywave_gui/session/session_panel.dart';
import 'package:skywave_gui/session/shell_view.dart';
import 'package:skywave_gui/session/timeline_rows.dart';
import 'package:skywave_gui/session/timeline_view.dart';
import 'package:skywave_gui/session/trust_command.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/workdir/opening.dart';

typedef SessionChannel = PageChannel<SessionShown, SessionIntent>;

/// The open session: its header (back, title, approvals), a bar under it
/// while the link connects, the view tabs ([_ViewTabs]: Chat, Shell,
/// Screen, with Search in Chat; none in a
/// subagent's view), the search bar while a search is open, the view (the
/// timeline, the shell runs or the app screen), the Now strip
/// ([NowStripView]: the agent's state, its step and Stop, or the approval
/// or question it waits on) in every view, and the composer; the rename
/// dialog over it while open. A tap on the title opens the session panel
/// ([SessionPanel]): a sheet, or beside the page on a window wide enough,
/// where a header button shows and hides it. The Now strip's background
/// count opens the background work alone, in a sheet on every width.
///
/// The session's name and place, what the panel says of it and does to it,
/// its contexts and background work, the view shown with its tabs or the
/// subagent's header, the Now strip with what the agent asks, how the agent
/// is set, the composer, the shell runs and the app screen come and go by
/// [channel]; the timeline's rows and its search by [timeline], as changes. What a row action asks of Dart (copy, open a file, scroll to a
/// row) it does once, and says its note under the row. A session and its
/// subagents' views, each a page of its own, share the channel: the one
/// [onTop] opens it on its view, and covers it once covered, so Rust knows
/// the session is out of view. A subagent's page is a route of Dart's: Open
/// on a row or a task asks [onSubagent] for it, and back closes it.
///
/// Desktop keys, as in the TUI: Ctrl+X interrupts (unless text is
/// selected: then it cuts; in the Shell tab it stops the shell), Ctrl+F
/// searches, Ctrl+Shift+A approves and Ctrl+Shift+D denies the approval
/// on screen (or declines the question), PgUp/PgDn scroll, Esc closes the
/// search, leaves the composer, or goes back.
class SessionPage extends StatefulWidget {
  const SessionPage({
    required this.channel,
    required this.timeline,
    required this.onTop,
    required this.link,
    required this.sessionId,
    required this.subagent,
    required this.onBack,
    required this.onGone,
    required this.onOpenSession,
    required this.onSubagent,
    required this.onSearch,
    required this.onDetails,
    required this.onWorkdir,
    required this.onCrop,
    required this.openText,
    this.hit,
    this.onHitTaken,
    super.key,
  });

  final SessionChannel channel;

  /// The timeline's rows and search, of every session page (D72): the page
  /// takes its own view's.
  final Stream<TimelineShown> timeline;

  /// Nothing covers the page.
  final bool onTop;
  final AppBarLink link;

  final String sessionId;

  /// The `Agent` call of the subagent whose page this is; null on the
  /// session's own.
  final String? subagent;

  /// Goes back: out of a subagent's page, or out of the session.
  final VoidCallback onBack;

  /// Closes the session's pages: Rust said this device no longer holds it.
  final VoidCallback onGone;

  /// Opens another session's page: one Rust named for the page to open, or
  /// that of a moved context.
  final ValueChanged<String> onOpenSession;

  /// Opens the page of the subagent that the `Agent` call started, over this
  /// one.
  final ValueChanged<String> onSubagent;

  /// Opens the search page, scoped to this session.
  final VoidCallback onSearch;

  /// Opens the session's info page.
  final VoidCallback onDetails;

  /// Opens the session's workdir page.
  final VoidCallback onWorkdir;

  /// Opens the crop page on an output.
  final void Function(BlobTargetView target) onCrop;

  /// Opens a file on this device as plain text, for a row's Open.
  final OpenTextFile openText;

  /// The search page hit to open the session at: the page's next `Open`
  /// carries it, then hands it to [onHitTaken].
  final SessionHit? hit;
  final ValueChanged<SessionHit>? onHitTaken;

  @override
  State<SessionPage> createState() => _SessionPageState();
}

class _SessionPageState extends State<SessionPage> {
  /// The openings of the session page in this run of the app.
  static int _visits = 0;

  /// Names this page's last `Open`, and its `Close`; null before the first.
  /// Each `Open` has its own: the page under a closed subagent's opens again
  /// before the closed one's `Close` comes.
  int? _visit;

  late final StreamSubscription<SessionShown> _subscription;

  /// The last page Rust sent, for this widget and for its sheets, which stay
  /// open across updates; [_page] once it is this session's.
  final _shown = ValueNotifier<SessionShownPage?>(null);

  /// Why the last intent failed, shown until the user's next one: on the
  /// page, and on a sheet of its while one is open, which would cover it.
  final _failure = ValueNotifier<String?>(null);

  /// Where a message's link that did not open is told: Rust words it, and
  /// the link's dialog and the reader show [_failure], its answer.
  late final _links = LinkFailures(
    report: (reason) => _send(
      SessionIntentLinkNotOpened(sessionId: _sessionId, reason: reason),
    ),
    failure: _failure,
  );

  /// The session whose new name is asked for, as it was then.
  SessionShownPage? _renaming;

  /// The rows and search of this page's view: the session's own, or the
  /// subagent's. A lost change opens the page again, which answers with them
  /// whole.
  late final _timeline = TimelineRows(
    shown: widget.timeline,
    sessionId: widget.sessionId,
    subagent: widget.subagent,
    onLost: _open,
  );

  /// A search is open in [_timeline], as last taken.
  bool _searching = false;

  final _timelineView = GlobalKey<TimelineViewState>();
  final _composerFocus = FocusNode(debugLabel: 'composer');
  final _searchFocus = FocusNode(debugLabel: 'search');

  /// The hit an `Open` carried last, so the next one does not again.
  SessionHit? _hitSent;

  /// The number of the row effect carried out last since the last `Open`.
  int? _effectDone;

  /// The last session Rust named for the page to open, opened already. Each
  /// one named is another, so it is never opened twice.
  String? _opened;

  String get _sessionId => widget.sessionId;

  /// What Rust last said of this session; null before it answers.
  SessionShownPage? get _page => _pageOf(_sessionId);

  SessionShownPage? _pageOf(String sessionId) => switch (_shown.value) {
    final shown? when shown.sessionId == sessionId => shown,
    _ => null,
  };

  /// The tab shown; a subagent's page has its timeline only. Null before Rust
  /// answers.
  SessionViewKind? get _view => widget.subagent != null
      ? SessionViewKind.chat
      : switch (_page?.shown) {
          ShownViewSession(:final view) => view,
          _ => null,
        };

  bool get _shell => _view == SessionViewKind.shell;

  bool get _chat => _view == SessionViewKind.chat;

  /// The subagent [page] is of; null for the session's own view.
  static SubagentHeaderView? _subagentOf(SessionShownPage? page) =>
      switch (page?.shown) {
        ShownViewSubagent(:final subagent) => subagent,
        _ => null,
      };

  /// The session for the page's sheets, which stay open across updates.
  late final _work = ValueNotifier<String>(widget.sessionId);

  /// Whether the session panel shows beside the page, on a window it fits
  /// beside. Held here only: each session page opens with it shown.
  bool _panelOpen = true;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    _timeline.addListener(_onRows);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  /// Opens the channel on this session, if the page is on top. A covered page
  /// does it once it is back there.
  void _open() {
    if (!widget.onTop) return;
    final visit = _visit = ++_visits;
    final hit = identical(widget.hit, _hitSent) ? null : widget.hit;
    _effectDone = null;
    widget.channel.send(
      SessionIntentOpen(
        epoch: widget.channel.epoch.value,
        visit: visit,
        sessionId: _sessionId,
        subagent: widget.subagent,
        hit: hit,
      ),
    );
    if (hit != null) {
      _hitSent = hit;
      widget.onHitTaken?.call(hit);
    }
  }

  void _onShown(SessionShown shown) {
    switch (shown) {
      case SessionShownFailed(:final message):
        if (widget.onTop) setState(() => _failure.value = message);
      case SessionShownGone(:final sessionId):
        if (sessionId == _sessionId) widget.onGone();
      case final SessionShownPage page:
        if (page.sessionId != _sessionId) return;
        // Of the session's other page: this one is covered by it, or going.
        if (_subagentOf(page)?.call != widget.subagent) return;
        // The hub sends the page with every change of the rows, mostly as
        // it was: rebuilding it all for an equal one costs a frame.
        if (page != _shown.value) setState(() => _shown.value = page);
        _carryOut(page.rowEffect);
        _openNamed(page.openedId);
    }
  }

  /// Takes the rows' change: a search that opens hands the keyboard to the
  /// timeline, for n/N. What shows them listens to [_timeline] itself.
  void _onRows() {
    final searching = _timeline.search != null;
    if (searching && !_searching) _focusTimelineAfterFrame();
    _searching = searching;
  }

  /// Sends the switch [intent] makes of what the user picked, if anything.
  Future<void> _switch<T extends Object>(
    Future<T?> picking,
    SessionIntent Function(T picked) intent,
  ) async {
    final picked = await picking;
    if (picked != null) _send(intent(picked));
  }

  void _send(SessionIntent intent) {
    // The page may go while a dialog of its is open.
    if (!mounted) return;
    // Not each keystroke rebuilds the page: only one that clears a failure.
    if (_failure.value != null) setState(() => _failure.value = null);
    widget.channel.send(intent);
  }

  /// Does what a row action asks of Dart, once per number: copies, opens the
  /// file, or brings the row into view once it is laid out. A note needs
  /// nothing done: it shows under its row.
  void _carryOut(RowEffectView? effect) {
    if (effect == null || effect.number == _effectDone) return;
    _effectDone = effect.number;
    switch (effect.kind) {
      case RowEffectKindCopy(:final text):
        unawaited(Clipboard.setData(ClipboardData(text: text)));
      case RowEffectKindOpen(:final path):
        unawaited(_openFile(path));
      case RowEffectKindReveal():
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted) _timelineView.currentState?.reveal(effect.key);
        });
      case _:
    }
  }

  /// Opens the session Rust named, once: New session here's, or that of a
  /// context this page moved.
  void _openNamed(String? sessionId) {
    if (sessionId == null || sessionId == _opened) return;
    _opened = sessionId;
    widget.onOpenSession(sessionId);
  }

  Future<void> _openFile(String path) async {
    try {
      await widget.openText(path);
    } on Exception catch (error) {
      // Rust words it, and answers with why.
      _send(
        SessionIntentOpenFailed(sessionId: widget.sessionId, reason: '$error'),
      );
    }
  }

  /// The note of the user's last row action, by the row it was asked on.
  static ({String key, String text})? _rowNote(SessionShownPage? page) =>
      switch (page?.rowEffect) {
        RowEffectView(:final key, kind: RowEffectKindCopy(:final note)) ||
        RowEffectView(
          :final key,
          kind: RowEffectKindNote(:final note),
        ) => (key: key, text: note),
        _ => null,
      };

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
    final moved = widget.sessionId != oldWidget.sessionId;
    // The rename goes with what it was asked over.
    if (moved || !widget.onTop) _renaming = null;
    final hit =
        widget.onTop && widget.hit != null && !identical(widget.hit, _hitSent);
    // Covered, the session is out of view: Rust hears it by the cover.
    if (!widget.onTop && oldWidget.onTop) _close(covered: true);
    _timeline.follow(widget.sessionId, widget.subagent);
    if (moved || (widget.onTop && !oldWidget.onTop) || hit) _open();
    // After the frame: the sheet rebuilds from these, not during our build.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _work.value = widget.sessionId;
      if (moved) setState(() => _failure.value = null);
    });
  }

  /// Ends the page's last visit, if one is open: [covered] by another page,
  /// or gone.
  void _close({required bool covered}) {
    if (_visit case final visit?) {
      widget.channel.send(
        covered
            ? SessionIntentCover(visit: visit)
            : SessionIntentClose(visit: visit),
      );
    }
    _visit = null;
  }

  @override
  void dispose() {
    widget.channel.epoch.removeListener(_open);
    _close(covered: false);
    unawaited(_subscription.cancel());
    _timeline
      ..removeListener(_onRows)
      ..dispose();
    _shown.dispose();
    _failure.dispose();
    _composerFocus.dispose();
    _searchFocus.dispose();
    _work.dispose();
    super.dispose();
  }

  /// Runs [go], after a confirmation naming what it ends when the agent has
  /// background work an action that stops it would end or pause. Nothing
  /// before Rust has said whether it has.
  Future<void> _stopping(
    String Function(StopHeadings) heading,
    String action,
    VoidCallback go,
  ) async {
    final work = _page?.work;
    if (work == null) return;
    if (work.stopWarning case final warning?) {
      final ok = await confirmStop(
        context,
        heading: heading(work.stopHeadings),
        warning: warning,
        action: action,
      );
      if (!ok || !mounted) return;
    }
    go();
  }

  /// Stops the task of the subagent shown, once confirmed. Nothing before
  /// Rust has worded the question.
  Future<void> _stopSubagent(SubagentHeaderView subagent, String task) async {
    final page = _page;
    if (page == null) return;
    final ok = await confirmStop(
      context,
      heading: page.work.stopHeadings.stopTask,
      warning: subagent.title,
      action: 'Stop subagent',
    );
    if (!ok) return;
    _send(SessionIntentStopTask(sessionId: page.sessionId, taskId: task));
  }

  /// The Now strip's Stop: interrupts the turn, or stops the task of the
  /// subagent shown.
  void _stopNow(NowStop stop) {
    switch (stop.target) {
      case StopTargetInterrupt():
        _interrupt();
      case StopTargetTask(:final taskId):
        if (_subagentOf(_page) case final subagent?) {
          _stopSubagent(subagent, taskId);
        }
    }
  }

  /// Interrupts the agent's turn, if Rust says there is one to interrupt.
  void _interrupt() {
    final page = _page;
    if (page == null || !page.now.canInterrupt) return;
    _send(SessionIntentInterrupt(sessionId: page.sessionId));
  }

  /// The session panel over [page]; [onLeave] closes its sheet.
  Widget _panel(SessionShownPage page, {VoidCallback? onLeave}) {
    return SessionPanel(
      page: page,
      sendSession: _send,
      onRename: () => setState(() => _renaming = page),
      stopping: _stopping,
      // The page's context: a sheet's is gone once it closes.
      onPickContext: () => pickContext(
        context,
        page,
        sendSession: _send,
        openSession: widget.onOpenSession,
      ),
      onDetails: widget.onDetails,
      onWorkdir: widget.onWorkdir,
      onSubagent: widget.onSubagent,
      onLeave: onLeave,
    );
  }

  /// Shows [view], a tab; the Shell tab hands the keyboard to its
  /// composer, to type a command.
  void _showView(SessionViewKind view) {
    _send(SessionIntentShowView(sessionId: _sessionId, view: view));
    if (view == SessionViewKind.shell) _composerFocus.requestFocus();
  }

  /// Opens the session panel: beside the page where it fits, else as a
  /// sheet that follows the page while open.
  void _openPanel() {
    if (fitsSidePanel(context)) {
      setState(() => _panelOpen = true);
      return;
    }
    _openSheet((page, leave) => _panel(page, onLeave: leave));
  }

  /// Opens the background work alone, as the Now strip's count asks: a
  /// sheet on every width, the side panel's other sections being no
  /// answer to the count.
  void _openWork() => _openSheet(
    (page, leave) => BackgroundWorkSheet(
      page: page,
      sendSession: _send,
      onSubagent: widget.onSubagent,
      onLeave: leave,
    ),
  );

  /// Opens the agent settings in a sheet; a setting's dialog opens over
  /// the page once it closes, and its switch is for the session it opened on.
  void _openAgentSettings() => _openSheet((page, leave) {
    final SessionShownPage(:sessionId, :agent, :safetyCheck) = page;
    // The page's context: a sheet's is gone once it closes.
    return AgentSettingsSheet(
      settings: page,
      onMode: () => _switch(
        pickMode(context, agent),
        (mode) => SessionIntentSetMode(sessionId: sessionId, mode: mode),
      ),
      onModel: () => _switch(
        pickModel(context, agent),
        (model) => SessionIntentSetModel(sessionId: sessionId, model: model),
      ),
      onEffort: () => _switch(
        pickEffort(context, agent),
        (effort) =>
            SessionIntentSetEffort(sessionId: sessionId, effort: effort),
      ),
      onSafetyCheck: () => _switch(
        pickSafetyCheck(context, safetyCheck),
        (on) => SessionIntentSetSafetyCheck(sessionId: sessionId, on: on),
      ),
      page: context,
      onLeave: leave,
    );
  });

  /// Opens a sheet built by [build] from what Rust last said of the session
  /// on screen, so it follows both while open; empty until Rust has answered.
  /// The callback [build] gets closes it.
  void _openSheet(
    Widget Function(SessionShownPage page, VoidCallback leave) build,
  ) {
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheet) => SafeArea(
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(sheet).height * 0.85,
          ),
          child: ListenableBuilder(
            listenable: Listenable.merge([_work, _shown, _failure]),
            builder: (_, _) => switch (_pageOf(_work.value)) {
              final page? => Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (_failure.value case final failure?)
                    FailureNote(message: failure),
                  Flexible(child: build(page, () => Navigator.of(sheet).pop())),
                ],
              ),
              null => const SizedBox.shrink(),
            },
          ),
        ),
      ),
    );
  }

  /// The ask the agent waits on, one at a time: its id, and the timeline
  /// row of its call when the timeline has it. An approval and a question
  /// never wait together.
  static ({String id, String? callKey})? _asked(SessionShownPage? page) =>
      switch (page?.ask) {
        AskViewApproval(:final approval) => (
          id: approval.approvalId,
          callKey: approval.callKey,
        ),
        AskViewQuestion(:final question) => (
          id: question.questionId,
          callKey: question.callKey,
        ),
        _ => null,
      };

  /// The ask whose call Show in chat revealed: its row stays highlighted
  /// until the ask is gone (answered, or another one waits).
  String? _shownAsk;

  /// The row Show in chat revealed, while its ask waits.
  String? get _highlight => switch (_asked(_page)) {
    (:final id, :final callKey) when id == _shownAsk => callKey,
    _ => null,
  };

  /// The ask the Now strip shows, if the agent waits on one.
  Widget? _ask(SessionShownPage? page) {
    final asked = _asked(page);
    if (page == null || asked == null) return null;
    final key = asked.callKey;
    final onShowCall = key == null ? null : () => _showAsked(asked.id, key);
    final sessionId = page.sessionId;
    return switch (page.ask) {
      AskViewApproval(:final approval) => ApprovalAskView(
        approval: approval,
        onResolve: (decision) => _resolve(sessionId, asked.id, decision),
        onAlways: () => _approveAlways(sessionId, approval),
        onTrust: () => _trust(sessionId, approval),
        onDownload: (blob) => _send(
          SessionIntentDownloadBlob(sessionId: sessionId, blobId: blob),
        ),
        onOpenFull: (blob) =>
            _send(SessionIntentOpenFull(sessionId: sessionId, blobId: blob)),
        links: _links,
        onShowCall: onShowCall,
      ),
      AskViewQuestion(:final question) => QuestionAskView(
        question: question,
        onPick: (part, option, {required on}) => _send(
          SessionIntentPick(
            sessionId: sessionId,
            questionId: asked.id,
            part: part,
            option: option,
            on: on,
          ),
        ),
        onWrite: (part, text) => _send(
          SessionIntentWriteAnswer(
            sessionId: sessionId,
            questionId: asked.id,
            part: part,
            rev: question.parts[part].own.rev,
            text: text,
          ),
        ),
        onSend: () => _send(
          SessionIntentSendAnswers(sessionId: sessionId, questionId: asked.id),
        ),
        onDecline: () => _resolve(sessionId, asked.id, DecisionView.deny),
        onShowCall: onShowCall,
      ),
      _ => null,
    };
  }

  void _resolve(
    String sessionId,
    String approvalId,
    DecisionView decision, {
    int? rule,
  }) => _send(
    SessionIntentResolve(
      sessionId: sessionId,
      approvalId: approvalId,
      decision: decision,
      rule: rule,
    ),
  );

  /// Approves with the one rule offered, or with the one picked from several.
  Future<void> _approveAlways(
    String sessionId,
    ApprovalPromptView approval,
  ) async {
    final rule = await ruleToAlwaysAllow(context, approval);
    if (rule == null) return;
    _resolve(sessionId, approval.approvalId, DecisionView.approve, rule: rule);
  }

  /// Trusts the prefixes the user keeps, and approves.
  Future<void> _trust(String sessionId, ApprovalPromptView approval) async {
    final rules = await askTrustCommand(
      context,
      approval.commands,
      confirmLabel: 'Trust and approve',
    );
    if (rules == null || rules.isEmpty) return;
    _send(
      SessionIntentTrustAndApprove(
        sessionId: sessionId,
        approvalId: approval.approvalId,
        rules: rules,
      ),
    );
  }

  /// Show in chat: reveals the ask's call, expanded and highlighted.
  void _showAsked(String id, String key) {
    setState(() => _shownAsk = id);
    _showCall(key);
  }

  /// Reveals the call an ask waits on, expanded: Rust unfolds the run of
  /// steps it is folded into, and its answer's row effect scrolls to it.
  void _showCall(String key) =>
      _send(SessionIntentShowCall(sessionId: _sessionId, key: key));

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
        _send(SessionIntentStopShell(sessionId: _sessionId));
      } else {
        _interrupt();
      }
      return KeyEventResult.handled;
    }
    // The timeline's: the run list and the app screen have neither search
    // nor pages.
    if (!_chat &&
        ((ctrl && key == LogicalKeyboardKey.keyF) ||
            key == LogicalKeyboardKey.pageUp ||
            key == LogicalKeyboardKey.pageDown)) {
      return KeyEventResult.ignored;
    }
    if (ctrl && key == LogicalKeyboardKey.keyF) {
      widget.onSearch();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.pageUp ||
        key == LogicalKeyboardKey.pageDown) {
      timeline?.page(older: key == LogicalKeyboardKey.pageUp);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.escape) {
      if (_timeline.search != null) {
        _send(SessionIntentCloseSearch(sessionId: _sessionId));
      } else if (_composerFocus.hasFocus) {
        timeline?.focusNode.requestFocus();
      } else {
        widget.onBack();
      }
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// Ctrl+Shift+A approves and Ctrl+Shift+D denies the approval in the
  /// Now strip; with none, Ctrl+Shift+D declines the question. Rust drops a
  /// second answer.
  void _answer({required bool approve}) {
    final page = _page;
    if (page == null) return;
    switch (page.ask) {
      case AskViewApproval(:final approval) when approval.canAnswer:
        _resolve(
          page.sessionId,
          approval.approvalId,
          approve ? DecisionView.approve : DecisionView.deny,
        );
      case AskViewQuestion(:final question) when question.canAnswer && !approve:
        _resolve(page.sessionId, question.questionId, DecisionView.deny);
      case _:
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final shown = _page;
    final compact = isCompact(context);
    final side = fitsSidePanel(context);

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
              BackButton(onPressed: widget.onBack),
              const SizedBox(width: 4),
              Expanded(
                child: InkWell(
                  key: const Key('session-title'),
                  borderRadius: BorderRadius.circular(8),
                  onTap: _openPanel,
                  child: _Title(
                    frame: shown?.frame,
                    subagent: _subagentOf(shown),
                    compact: compact,
                    link: widget.link,
                  ),
                ),
              ),
              ApprovalsButton(link: widget.link),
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
        flexibleSpace: LinkProgress(link: widget.link),
      ),
      body: Column(
        children: [
          // The strip as tall as it needs, up to half the height under the
          // header: an ask shrinks and scrolls inside with the keyboard up,
          // and the view takes the rest, the tabs and banners coming out of
          // the view's share, not the strip's. A `Flexible` strip would not
          // give back what it leaves of its half, and that height would
          // gape under the composer.
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) => Column(
                children: [
                  // Its height is kept until Rust answers: nothing under it
                  // moves then.
                  if (widget.subagent == null)
                    switch (shown?.shown) {
                      ShownViewSession(:final view, :final tabs) => _ViewTabs(
                        view: view,
                        tabs: tabs,
                        onShow: _showView,
                        onSearch: widget.onSearch,
                      ),
                      _ => const SizedBox(height: viewTabsHeight),
                    },
                  if (shown?.frame.archivedLabel case final archived?)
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
                  if (shown?.contexts.viewingHint case final hint?)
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
                  // The timeline's: kept, not shown, over another view.
                  if (_chat)
                    ListenableBuilder(
                      listenable: _timeline,
                      builder: (_, _) => switch (_timeline.search) {
                        final search? => SessionSearchBar(
                          search: search,
                          onStep: (older) => _send(
                            SessionIntentStepSearch(
                              sessionId: _sessionId,
                              older: older,
                            ),
                          ),
                          onClose: () => _send(
                            SessionIntentCloseSearch(sessionId: _sessionId),
                          ),
                          focusNode: _searchFocus,
                          onEdit: widget.onSearch,
                        ),
                        null => const SizedBox.shrink(),
                      },
                    ),
                  Expanded(
                    child: switch (_view) {
                      // Only the timeline follows each change of the rows.
                      SessionViewKind.chat => ListenableBuilder(
                        listenable: _timeline,
                        builder: (_, _) => TimelineView(
                          key: _timelineView,
                          sessionId: _sessionId,
                          rows: _timeline.rows,
                          search: _timeline.search,
                          subagent: widget.subagent,
                          sendSession: _send,
                          onRead: (key) => showReader(
                            context,
                            shown: _shown,
                            timeline: _timeline,
                            rowKey: key,
                            sendSession: _send,
                            links: _links,
                          ),
                          links: _links,
                          note: _rowNote(shown),
                          onSubagent: widget.onSubagent,
                          onCrop: widget.onCrop,
                          highlight: _highlight,
                        ),
                      ),
                      SessionViewKind.shell => ShellView(
                        link: widget.link,
                        sessionId: _sessionId,
                        runs: shown?.shell ?? const [],
                        shown: _shown,
                        sendSession: _send,
                        onCrop: widget.onCrop,
                      ),
                      SessionViewKind.screen => AppScreenView(
                        sessionId: _sessionId,
                        pane: shown?.appScreen,
                        sendSession: _send,
                      ),
                      null => const SizedBox.shrink(),
                    },
                  ),
                  ConstrainedBox(
                    constraints: BoxConstraints(
                      maxHeight: constraints.maxHeight / 2,
                    ),
                    child: _Column(
                      child: NowStripView(
                        now: shown?.now,
                        onStop: _stopNow,
                        onBackground: _openWork,
                        onRetry: () => _send(
                          SessionIntentRetryLink(sessionId: _sessionId),
                        ),
                        ask: _ask(shown),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
          if (_failure.value case final failure?)
            _Column(child: FailureNote(message: failure)),
          ColoredBox(
            color: theme.colorScheme.surfaceContainer,
            child: _Column(
              // The page changes with the agent's work far more often than
              // the composer does, which costs most of a page's rebuild.
              child: _Kept(
                inputs: (
                  _sessionId,
                  shown?.composer,
                  shown?.attachments,
                  _asked(shown) == null,
                  shown?.agent,
                  shown?.safetyCheck,
                ),
                build: () => Composer(
                  sessionId: _sessionId,
                  composer: shown?.composer,
                  attachments: shown?.attachments,
                  sendPage: _send,
                  focusNode: _composerFocus,
                  // What is typed now waits for the turn, which waits on
                  // the answer: it does not answer the ask.
                  hint: _asked(shown) == null
                      ? null
                      : 'Message for after this turn',
                  settings: switch (shown) {
                    // It reads the agent's settings and the safety check.
                    final settings? => AgentSettingsPill(
                      settings: settings,
                      onPressed: _openAgentSettings,
                    ),
                    null => null,
                  },
                ),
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
            crossAxisAlignment: CrossAxisAlignment.stretch,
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
                    child: SafeArea(
                      left: false,
                      child: shown == null
                          ? const SizedBox.shrink()
                          : _panel(shown),
                    ),
                  ),
                ),
            ],
          ),
        ),
        if (_renaming case final renaming?)
          Positioned.fill(
            child: RenameDialog(
              key: ValueKey(renaming.sessionId),
              initial: renaming.frame.renameInitial,
              onSubmit: (name) {
                setState(() => _renaming = null);
                _send(
                  SessionIntentRename(
                    sessionId: renaming.sessionId,
                    name: name,
                  ),
                );
              },
              onCancel: () => setState(() => _renaming = null),
            ),
          ),
        if (shown?.recreate case final recreate?)
          Positioned.fill(
            child: CreateDialog(
              prompt: recreate,
              failure: _failure.value,
              send: (intent) => _send(
                SessionIntentRecreate(
                  sessionId: shown!.sessionId,
                  intent: intent,
                ),
              ),
            ),
          ),
      ],
    );
  }
}

/// The widget [build] makes, made again only when [inputs] are no longer
/// equal to those it was made from; else the same widget, which Flutter
/// skips. [build] reads nothing but [inputs] and callbacks that read the
/// page when called: no inherited widget, which would not rebuild it.
class _Kept extends StatefulWidget {
  const _Kept({required this.inputs, required this.build});

  final Object? inputs;
  final Widget Function() build;

  @override
  State<_Kept> createState() => _KeptState();
}

class _KeptState extends State<_Kept> {
  late Object? _inputs = widget.inputs;
  late Widget _child = widget.build();

  @override
  Widget build(BuildContext context) {
    if (widget.inputs != _inputs) {
      _inputs = widget.inputs;
      _child = widget.build();
    }
    return _child;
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

/// The view tabs' row height, its border included.
const viewTabsHeight = 40.0;

/// The tabs under the header: the views as Rust lists them (Chat, Shell,
/// Screen; none when Chat is the only one), then in the chat view Search at
/// the right end.
class _ViewTabs extends StatelessWidget {
  const _ViewTabs({
    required this.view,
    required this.tabs,
    required this.onShow,
    required this.onSearch,
  });

  final SessionViewKind view;
  final List<ViewTab> tabs;
  final ValueChanged<SessionViewKind> onShow;
  final VoidCallback onSearch;

  static IconData _icon(SessionViewKind kind) => switch (kind) {
    SessionViewKind.chat => Icons.chat_bubble_outline,
    SessionViewKind.shell => Icons.terminal,
    SessionViewKind.screen => Icons.phone_android,
  };

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: theme.colorScheme.surface,
        border: Border(
          bottom: BorderSide(color: theme.colorScheme.outlineVariant),
        ),
      ),
      // Compact, as the mockup's row: it takes its height from the view.
      child: Theme(
        data: theme.copyWith(
          visualDensity: VisualDensity.compact,
          materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
        ),
        child: _Column(
          child: Container(
            height: viewTabsHeight,
            padding: const EdgeInsets.fromLTRB(12, 0, 8, 0),
            child: Row(
              children: [
                if (tabs.isNotEmpty)
                  SegmentedButton<SessionViewKind>(
                    key: const Key('view-tabs'),
                    showSelectedIcon: false,
                    segments: [
                      for (final tab in tabs)
                        ButtonSegment(
                          value: tab.kind,
                          icon: Icon(_icon(tab.kind), size: 18),
                          label: Text(tab.label),
                        ),
                    ],
                    selected: {view},
                    onSelectionChanged: (selected) => onShow(selected.first),
                  ),
                const Spacer(),
                if (view == SessionViewKind.chat)
                  IconButton(
                    tooltip: 'Search (Ctrl+F)',
                    onPressed: onSearch,
                    icon: const Icon(Icons.search),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The header's title: the session's name with its rename on the way,
/// then the workdir, or the link's status line while the link is on its
/// way back; in a subagent's view, the subagent's title with how it
/// stands, then where it is (`work › outer`). Blank before Rust has named the
/// session. The agent's state is on the Now strip.
class _Title extends StatelessWidget {
  const _Title({
    required this.frame,
    required this.subagent,
    required this.compact,
    required this.link,
  });

  final SessionFrameView? frame;

  /// The subagent whose view this is; null in the session's own.
  final SubagentHeaderView? subagent;

  /// Under the title the workdir's last component, not its path: the
  /// session panel shows the path whole.
  final bool compact;

  final AppBarLink link;

  /// The toolbar's height: the standard one, or taller when the text
  /// scale makes the title's two lines and a margin (8) need more.
  static double heightOf(BuildContext context) =>
      LinkTitle.heightFor(context, Theme.of(context).textTheme.titleMedium!);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final sub = theme.textTheme.labelMedium?.copyWith(color: colors.muted);
    final subagent = this.subagent;
    final under =
        subagent?.trail ?? (compact ? frame?.workdirName : frame?.workdir);
    return LinkTitle(
      link: link,
      // Retry lives in the Now strip while offline: one home for it.
      offersRetry: false,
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
              subagent?.title ?? frame?.title ?? '',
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
          ] else if (frame?.rename case final rename?) ...[
            const SizedBox(width: 8),
            StateBadge(
              label: rename.label,
              color: rename.failed
                  ? theme.colorScheme.error
                  : theme.colorScheme.primary,
            ),
          ],
        ],
      ),
    );
  }
}
