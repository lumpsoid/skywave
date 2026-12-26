import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/session/timeline_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// A row of any kind, plain unless told otherwise: it offers Copy alone.
/// Its offers follow its facts as Rust sends them: Copy names a tool's
/// output, and an [expandable] row folds as its kind and [expanded] say.
TimelineRow anyRow(
  String key,
  RowKind kind,
  String text, {
  String? author,
  bool own = false,
  bool expandable = false,
  bool expanded = false,
  bool copy = true,
  bool copyCall = false,
  bool snippet = false,
  TakeBack? takeBack,
  bool recreate = false,
  String? commandId,
  OutgoingView? outgoing,
  String? deliveryLabel,
  ToolFacts? tool,
  List<SectionView> sections = const [],
  List<MarkdownBlock> markdown = const [],
  bool readable = false,
  int? readerSection,
  List<RowImage> images = const [],
  List<RowFile> files = const [],
  bool canResendReplacing = false,
  String? timeLabel,
  String? mark,
  bool turnStart = false,
  bool unreadRule = false,
  String? stepsLabel,
  ToolState? stepsState,
}) => TimelineRow(
  key: key,
  kind: kind,
  author: author,
  own: own,
  text: text,
  markdown: markdown,
  readable: readable,
  readerSection: readerSection,
  mark: mark,
  timeLabel: timeLabel,
  turnStart: turnStart,
  unreadRule: unreadRule,
  selectable: true,
  expandable: expandable,
  expanded: expanded,
  outgoing: outgoing,
  deliveryLabel: deliveryLabel,
  offers: RowOffers(
    copy: !copy
        ? null
        : tool == null
        ? CopyOffer.text
        : CopyOffer.output,
    copyCall: copyCall,
    snippet: snippet,
    takeBack: takeBack,
    recreate: recreate,
    fold: !expandable
        ? null
        : switch ((kind == RowKind.steps, expanded)) {
            (true, true) => RowFold.foldSteps,
            (true, false) => RowFold.unfoldSteps,
            (false, true) => RowFold.collapse,
            (false, false) => RowFold.expand,
          },
  ),
  commandId: commandId,
  tool: tool,
  sections: sections,
  images: images,
  files: files,
  canResendReplacing: canResendReplacing,
  stepsLabel: stepsLabel,
  stepsState: stepsState,
);

ToolFacts shellFacts(
  String title, {
  ToolState state = ToolState.done,
  SafetyFeedbackFacts? feedback,
  List<List<String>> ruleCandidates = const [],
}) => ToolFacts(
  kind: ToolKindView.shell,
  name: 'Bash',
  title: title,
  state: state,
  stateLabel: 'exit 0 · 0.4s',
  feedback: feedback,
  ruleCandidates: ruleCandidates,
);

SectionView lines(
  List<String> texts, {
  BlobFacts? blob,
  bool cutShort = false,
  String? note,
  String? label,
  LineStyle style = LineStyle.plain,
}) => SectionView(
  format: SectionFormat.text,
  numbered: false,
  firstLine: 1,
  input: false,
  label: label,
  lines: [for (final t in texts) SectionLine(text: t, style: style)],
  markdown: const [],
  note: note,
  blob: blob,
  cutShort: cutShort,
);

const noAttachments = AttachmentsView(
  images: [],
  files: [],
  preparing: 0,
  refusals: [],
);

/// A composer holding [text], its field filled at [rev], its cursor at the
/// end unless [cursor] says otherwise. It can be sent when it holds more than
/// blanks, unless [canSend] says otherwise.
ComposerScreenView composerWith({
  String text = '',
  int? cursor,
  int rev = 1,
  ComposerModeView mode = ComposerModeView.agent,
  String? historyLabel,
  HistorySearchView? historySearch,
  String? toLabel,
  ShellPromptView? prompt,
  MicrophoneView microphone = MicrophoneView.off,
  ComposerTranscription? transcription,
  List<SnippetView> snippets = const [],
  bool canSaveSnippet = false,
  bool? canSend,
  String? sendNote,
  String? unsavedNote,
}) => ComposerScreenView(
  mode: mode,
  text: text,
  cursorUtf16: cursor ?? text.length,
  rev: rev,
  historyLabel: historyLabel,
  historySearch: historySearch,
  toLabel: toLabel,
  prompt: prompt,
  microphone: microphone,
  transcription: transcription,
  snippets: snippets,
  canSaveSnippet: canSaveSnippet,
  canSend: canSend ?? text.trim().isNotEmpty,
  sendNote: sendNote,
  unsavedNote: unsavedNote,
);

/// An empty agent composer, its field filled at rev 1.
const blankComposer = ComposerScreenView(
  mode: ComposerModeView.agent,
  text: '',
  cursorUtf16: 0,
  rev: 1,
  historyLabel: null,
  historySearch: null,
  toLabel: null,
  prompt: null,
  microphone: MicrophoneView.off,
  transcription: null,
  snippets: [],
  canSaveSnippet: false,
  canSend: false,
  sendNote: null,
  unsavedNote: null,
);

ModeOption _mode(
  PermissionModeView mode,
  String label, {
  bool current = false,
  bool confirm = false,
}) => ModeOption(
  mode: mode,
  label: label,
  detail: '$label detail',
  unasked: confirm,
  needsConfirmation: confirm,
  current: current,
  pending: false,
);

/// An agent in ask mode running Sonnet at medium effort, with every mode
/// and two models to switch to, and three efforts.
final askAgent = AgentSettingsView(
  modeLabel: 'ask',
  modelLabel: 'Sonnet',
  effortLabel: 'effort medium',
  pillLabel: 'ask · Sonnet · medium',
  pillShort: 'Sonnet · medium',
  modelName: 'model-s',
  modes: [
    _mode(PermissionModeView.ask, 'ask', current: true),
    _mode(PermissionModeView.acceptEdits, 'accept edits'),
    _mode(PermissionModeView.plan, 'plan'),
    _mode(PermissionModeView.auto, 'auto'),
    _mode(PermissionModeView.dontAsk, "don't ask"),
    _mode(PermissionModeView.bypass, 'bypass', confirm: true),
  ],
  models: const [
    ModelOption(
      id: 'sonnet',
      label: 'Sonnet',
      detail: 'fast',
      current: true,
      pending: false,
    ),
    ModelOption(id: 'opus', label: 'Opus', current: false, pending: false),
  ],
  efforts: const [
    EffortOption(
      effort: EffortView.low,
      label: 'low',
      current: false,
      pending: false,
    ),
    EffortOption(
      effort: EffortView.medium,
      label: 'medium',
      current: true,
      pending: false,
    ),
    EffortOption(
      effort: EffortView.high,
      label: 'high',
      current: false,
      pending: false,
    ),
  ],
);

/// The safety check off, with no switch on its way.
const safetyCheckOff = SafetyCheckView(
  label: 'safety check off',
  turnOn: true,
  on: false,
  pending: false,
);

/// The header and panel of a session named `work`, active, its agent up.
SessionFrameView frameWith({
  String title = 'work',
  String renameInitial = 'work',
  NoteView? rename,
  String? archivedLabel,
  bool canCreateHere = true,
  bool canStop = true,
  String? stopLabel,
  List<InfoFieldView> usage = const [],
  List<String> rules = const [],
  String? rulesLabel,
}) => SessionFrameView(
  title: title,
  renameInitial: renameInitial,
  rename: rename,
  workdir: '/home/me/skywave',
  workdirName: 'skywave',
  archived: archivedLabel != null,
  archivedLabel: archivedLabel,
  canCreateHere: canCreateHere,
  nextSessionId: 'n1',
  canStop: canStop,
  stopLabel: stopLabel,
  usage: usage,
  rules: rules,
  rulesLabel: rulesLabel,
);

/// A context that can't move, unless told otherwise; a switch and a view of
/// it are offered as for one that is not the current.
ContextRow contextRow(
  String id,
  String label, {
  bool current = false,
  bool? canView,
  ContextMoveView movement = const ContextMoveViewRefused(
    reason: "can't move yet",
  ),
  bool canDiscardMove = false,
}) => ContextRow(
  contextId: id,
  label: label,
  current: current,
  canSwitch: !current && movement is! ContextMoveViewMoved,
  canView: canView ?? !current,
  movement: movement,
  canDiscardMove: canDiscardMove,
);

/// The session's contexts: the first one alone and empty, unless told
/// otherwise.
ContextsView contextsWith({
  List<ContextRow>? rows,
  bool canStart = false,
  String startLabel = 'This context is empty',
  String? switchLabel,
  String? viewingHint,
}) {
  final all = rows ?? [contextRow('c1', 'start', current: true)];
  return ContextsView(
    rows: all,
    currentLabel: all.where((row) => row.current).firstOrNull?.label,
    canStart: canStart,
    startLabel: startLabel,
    switchLabel: switchLabel,
    viewingHint: viewingHint,
  );
}

/// The agent's background work, none unless given.
BackgroundWorkView workWith({
  String? label,
  List<TaskRow> tasks = const [],
  List<LoopRow> loops = const [],
  String? stopWarning,
}) => BackgroundWorkView(
  label: label,
  tasks: tasks,
  loops: loops,
  loopsNote: loops.isEmpty
      ? null
      : 'Loops as of the last turn; ask the agent to end one.',
  emptyLabel: 'Nothing is running in the background.',
  stopWarning: stopWarning,
  stopHeadings: const StopHeadings(
    stopAgent: 'Stop the agent?',
    newContext: 'Start a new context?',
    switchContext: 'Switch context?',
    stopTask: 'Stop this subagent?',
  ),
);

/// Rust's side of the session page's channel: it answers each `Open` with
/// [frame], [shown], [contexts], [now], [ask], [attachments], [composer],
/// [work], [agent], [safetyCheck], [rows], [search], [shell], [appScreen],
/// [rowEffect] and [recreate] once the frame that sent it is over, and records
/// what the page [sent]. The rows and search go on [timeline], as Rust's
/// `RowsSent` gives them: whole after each `Open`, then as a patch of what
/// changed, before the page that goes with them.
class FakeSession {
  FakeSession({
    SessionFrameView? frame,
    ShownView? shown,
    ContextsView? contexts,
    NowStrip? now,
    this.ask,
    this.attachments = noAttachments,
    this.composer = blankComposer,
    BackgroundWorkView? work,
    AgentSettingsView? agent,
    this.safetyCheck = safetyCheckOff,
    this.rows = const [],
    this.search,
    this.shell = const [],
    this.appScreen,
    this.rowEffect,
    this.recreate,
  }) : frame = frame ?? frameWith(),
       shown = shown ?? tabsWith(),
       contexts = contexts ?? contextsWith(),
       now = now ?? nowWith(),
       work = work ?? workWith(),
       agent = agent ?? askAgent;

  SessionFrameView frame;
  ShownView shown;
  ContextsView contexts;
  NowStrip now;

  /// Set, then [show], to change what the agent waits on.
  AskView? ask;
  AttachmentsView attachments;
  ComposerScreenView composer;
  BackgroundWorkView work;
  AgentSettingsView agent;
  SafetyCheckView safetyCheck;
  List<TimelineRow> rows;

  /// Set, then [show], to open, step or close the search.
  TimelineSearchView? search;

  /// The Shell tab's runs, oldest first.
  List<ShellRunView> shell;

  /// The app screen, while it is the view shown.
  ScreenPaneView? appScreen;

  /// Set, then [show], to ask something of Dart once.
  RowEffectView? rowEffect;

  /// The prompt that recreates the refused session, while it is open.
  CreatePrompt? recreate;

  /// Set, then [show], to name a session for Dart to open.
  String? openedId;

  /// False for a Rust that has not answered `Open` yet; [show] still does.
  bool answers = true;

  final sent = <SessionIntent>[];
  final epoch = ValueNotifier(0);
  final _shown = StreamController<SessionShown>.broadcast(sync: true);
  final _timeline = StreamController<TimelineShown>.broadcast(sync: true);

  /// The rows and search, as the page's [timeline] channel sends them.
  Stream<TimelineShown> get timeline => _timeline.stream;

  /// What was last sent on [timeline] since the last `Open`: the view, its
  /// rev, rows and search. Null after an `Open`, so the next is a `Reset`.
  ({
    String sessionId,
    String? subagent,
    int rev,
    List<TimelineRow> rows,
    TimelineSearchView? search,
  })?
  _rowsSent;
  int _revs = 0;

  late final channel = SessionChannel(
    shown: _shown.stream,
    send: _onSent,
    epoch: epoch,
  );

  /// What the user asked for: all but the page's own `Open`, `Close` and `Cover`,
  /// the `DraftEdited` of each keystroke and the timeline's `Following` (those
  /// are in [sent], [edits] and [following]).
  List<SessionIntent> get asked => [
    for (final intent in sent)
      if (intent is! SessionIntentOpen &&
          intent is! SessionIntentClose &&
          intent is! SessionIntentCover &&
          intent is! SessionIntentDraftEdited &&
          intent is! SessionIntentFollowing)
        intent,
  ];

  /// What the composer's field reported, in order.
  List<SessionIntentDraftEdited> get edits =>
      sent.whereType<SessionIntentDraftEdited>().toList();

  /// What the timeline reported of its newest row being on screen, in order.
  List<SessionIntentFollowing> get following =>
      sent.whereType<SessionIntentFollowing>().toList();

  void _onSent(SessionIntent intent) {
    sent.add(intent);
    // Rust forgets what the page held at every Open, answered or not.
    if (intent is SessionIntentOpen) _rowsSent = null;
    if (!answers) return;
    if (intent case SessionIntentOpen(:final sessionId)) {
      scheduleMicrotask(() => _show(sessionId));
    }
  }

  /// Sends the page as it changes; what is not given stays.
  void show({
    SessionFrameView? frame,
    ShownView? shown,
    ContextsView? contexts,
    NowStrip? now,
    AttachmentsView? attachments,
    ComposerScreenView? composer,
    BackgroundWorkView? work,
    AgentSettingsView? agent,
    SafetyCheckView? safetyCheck,
    List<TimelineRow>? rows,
    List<ShellRunView>? shell,
    ScreenPaneView? appScreen,
    String sessionId = 's1',
  }) {
    this.frame = frame ?? this.frame;
    this.shown = shown ?? this.shown;
    this.contexts = contexts ?? this.contexts;
    this.now = now ?? this.now;
    this.attachments = attachments ?? this.attachments;
    this.composer = composer ?? this.composer;
    this.work = work ?? this.work;
    this.agent = agent ?? this.agent;
    this.safetyCheck = safetyCheck ?? this.safetyCheck;
    this.rows = rows ?? this.rows;
    this.shell = shell ?? this.shell;
    this.appScreen = appScreen ?? this.appScreen;
    _show(sessionId);
  }

  void fail(String message) => _shown.add(SessionShownFailed(message: message));

  /// Rust says this device no longer holds [sessionId].
  void gone([String sessionId = 's1']) =>
      _shown.add(SessionShownGone(sessionId: sessionId));

  /// Sends [shown] as it is, as Rust would after decoding it.
  void send(SessionShown shown) => _shown.add(shown);

  void _show(String sessionId) {
    if (rowsUpdate(sessionId: sessionId) case final update?) {
      _timeline.add(update);
    }
    _shown.add(page(sessionId: sessionId));
  }

  /// Sends [update] as it is, as Rust would after decoding it.
  void sendRows(TimelineShown update) => _timeline.add(update);

  /// The rows and search of [sessionId]'s view as a page holds them once it
  /// opened there: Rust's `Reset`, already taken.
  TimelineRows rowsHeld({String sessionId = 's1'}) {
    final held = TimelineRows(
      shown: timeline,
      sessionId: sessionId,
      subagent: _subagent,
      onLost: () {},
    );
    _rowsSent = null;
    _timeline.add(rowsUpdate(sessionId: sessionId)!);
    return held;
  }

  String? get _subagent => switch (shown) {
    ShownViewSubagent(:final subagent) => subagent.call,
    _ => null,
  };

  /// What Rust sends on [timeline] for [rows] and [search] now, recorded as
  /// sent: every row after an `Open` or in another view, else the stretch
  /// that changed between the rows that did not; null when nothing changed.
  TimelineShown? rowsUpdate({String sessionId = 's1'}) {
    final subagent = _subagent;
    final before = _rowsSent;
    if (before == null ||
        before.sessionId != sessionId ||
        before.subagent != subagent) {
      final rev = ++_revs;
      _rowsSent = (
        sessionId: sessionId,
        subagent: subagent,
        rev: rev,
        rows: rows,
        search: search,
      );
      return TimelineShownReset(
        sessionId: sessionId,
        subagent: subagent,
        rev: rev,
        rows: rows,
        search: search,
      );
    }
    final old = before.rows;
    final sameRows = identical(old, rows) || listEquals(old, rows);
    if (sameRows && before.search == search) return null;
    final splices = <RowSplice>[];
    if (!sameRows) {
      var prefix = 0;
      while (prefix < old.length &&
          prefix < rows.length &&
          old[prefix] == rows[prefix]) {
        prefix++;
      }
      var suffix = 0;
      while (suffix < old.length - prefix &&
          suffix < rows.length - prefix &&
          old[old.length - 1 - suffix] == rows[rows.length - 1 - suffix]) {
        suffix++;
      }
      splices.add(
        RowSplice(
          at: prefix,
          removed: old.length - prefix - suffix,
          inserted: rows.sublist(prefix, rows.length - suffix),
        ),
      );
    }
    final rev = ++_revs;
    _rowsSent = (
      sessionId: sessionId,
      subagent: subagent,
      rev: rev,
      rows: rows,
      search: search,
    );
    return TimelineShownPatch(
      sessionId: sessionId,
      subagent: subagent,
      base: before.rev,
      rev: rev,
      splices: splices,
      search: switch (search) {
        _ when search == before.search => const SearchChangeSame(),
        null => const SearchChangeClosed(),
        final TimelineSearchView open => SearchChangeOpen(search: open),
      },
    );
  }

  /// The page as [show] would send it now.
  SessionShownPage page({String sessionId = 's1'}) => SessionShownPage(
    sessionId: sessionId,
    frame: frame,
    shown: shown,
    contexts: contexts,
    now: now,
    ask: ask,
    attachments: attachments,
    composer: composer,
    work: work,
    agent: agent,
    safetyCheck: safetyCheck,
    shell: shell,
    appScreen: appScreen,
    rowEffect: rowEffect,
    recreate: recreate,
    openedId: openedId,
  );
}

const _badges = {
  AgentState.idle: 'idle',
  AgentState.working: 'working',
  AgentState.awaitingApproval: 'approval',
  AgentState.errored: 'error',
  AgentState.stopped: 'stopped',
};

/// A page whose agent waits on [approval].
FakeSession asking(ApprovalPromptView approval) =>
    FakeSession(ask: AskViewApproval(approval: approval));

ApprovalPromptView approvalWith({
  String? from,
  String? callKey,
  String tool = 'Bash',
  String title = r'$ rm -rf build',
  String? detail,
  SectionView? preview,
  String? askedLabel,
  String? lost,
  List<String> rules = const [],
  List<List<String>> commands = const [],
  GivenAnswerView? answer,
}) => ApprovalPromptView(
  approvalId: 'a1',
  from: from,
  callKey: callKey,
  tool: tool,
  title: title,
  detail: detail,
  preview: preview,
  askedLabel: askedLabel,
  lost: lost,
  canAnswer: answer == null,
  rules: rules,
  always: switch (rules) {
    [] => null,
    [final rule] => AlwaysAllowView(
      label: 'Always allow $rule',
      rule: AlwaysRule.one,
    ),
    _ => const AlwaysAllowView(label: 'Always allow…', rule: AlwaysRule.pick),
  },
  commands: commands,
  answer: answer,
);

/// The session's own view on [view], with Shell and Screen offered as the
/// server's; Shell too while it is on, as Rust does. Chat alone has no tabs,
/// as Rust sends none.
ShownViewSession tabsWith({
  SessionViewKind view = SessionViewKind.chat,
  bool shell = false,
  bool screen = false,
}) {
  final withShell = shell || view == SessionViewKind.shell;
  return ShownViewSession(
    view: view,
    tabs: [
      if (withShell || screen)
        const ViewTab(kind: SessionViewKind.chat, label: 'Chat'),
      if (withShell) const ViewTab(kind: SessionViewKind.shell, label: 'Shell'),
      if (screen) const ViewTab(kind: SessionViewKind.screen, label: 'Screen'),
    ],
  );
}

/// A subagent's own view, headed by [header].
ShownViewSubagent shownSubagent(SubagentHeaderView header) =>
    ShownViewSubagent(subagent: header);

/// The session page of [sessionId] (with [subagent], that subagent's page),
/// recording, in [onOpenSession], the sessions it opens, and returns Rust's
/// side, which records what the page asked for and answers with [timeline]'s
/// rows and [search] (given, they replace [session]'s). A
/// test that changes what the page's channel shows gives its own [session];
/// the page listens to the one it was mounted with. Without one Rust answers with [composer] (blank by
/// default), on the tab of its mode, as Rust does; with one, [composer] (if
/// given) replaces the session's.
Future<FakeSession> pumpSession(
  WidgetTester tester, {
  required String sessionId,
  ValueChanged<String>? onOpenSession,
  String? subagent,
  VoidCallback? onBack,
  VoidCallback? onGone,
  ValueChanged<String>? onSubagent,
  List<TimelineRow>? timeline,
  FakeSession? session,
  ComposerScreenView? composer,
  TimelineSearchView? search,
  SessionHit? hit,
  VoidCallback? onSearch,
  VoidCallback? onDetails,
  VoidCallback? onWorkdir,
  void Function(BlobTargetView target)? onCrop,
  Future<void> Function(String source)? openText,
}) async {
  final from =
      session ??
      FakeSession(
        composer: composer ?? blankComposer,
        shown: tabsWith(
          view: composer?.mode == ComposerModeView.shell
              ? SessionViewKind.shell
              : SessionViewKind.chat,
        ),
      );
  if (timeline != null) from.rows = timeline;
  if (search != null) from.search = search;
  if (composer != null && session != null) {
    // A page already on this session takes it now, as from Rust.
    session.show(composer: composer);
  }
  await tester.pumpWidget(
    MaterialApp(
      home: SessionPage(
        // Another session's channel is another page.
        key: ObjectKey(from),
        channel: from.channel,
        timeline: from.timeline,
        onTop: true,
        link: silentLink(),
        sessionId: sessionId,
        subagent: subagent,
        hit: hit,
        onBack: onBack ?? () {},
        onGone: onGone ?? () {},
        onOpenSession: onOpenSession ?? (_) {},
        onSubagent: onSubagent ?? (_) {},
        onSearch: onSearch ?? () {},
        onDetails: onDetails ?? () {},
        onWorkdir: onWorkdir ?? () {},
        onCrop: onCrop ?? (_) {},
        openText: openText ?? (_) async {},
      ),
    ),
  );
  await tester.pumpAndSettle();
  return from;
}

/// The Now strip, idle unless told otherwise: Stop while there is a turn to
/// interrupt (or the shown subagent's [task] to stop).
NowStrip nowWith({
  AgentState state = AgentState.idle,
  bool canInterrupt = true,
  bool interruptBusy = false,
  String? interruptRefusal,
  String? task,
  NowBackground? background,
  NowStep? step,
  String? usageLabel,
  NowOffline? offline,
}) {
  final refusal = interruptRefusal == null
      ? null
      : 'Stop failed: $interruptRefusal';
  final NowStop? stop;
  if (task != null) {
    stop = NowStop(
      target: StopTargetTask(taskId: task),
      label: 'Stop subagent',
      busy: false,
      refused: false,
    );
  } else if (canInterrupt || interruptBusy) {
    stop = NowStop(
      target: const StopTargetInterrupt(),
      label: interruptBusy ? 'Stopping…' : refusal ?? 'Stop',
      busy: interruptBusy,
      refused: refusal != null,
    );
  } else {
    stop = null;
  }
  return NowStrip(
    state: state,
    stateLabel: 'agent ${_badges[state]}',
    step: step,
    usageLabel: usageLabel,
    background: background,
    stop: stop,
    canInterrupt: canInterrupt && !interruptBusy,
    interruptRefusal: refusal,
    offline: offline,
  );
}

/// The Now strip's offline view the hub sends while the link is down,
/// with [queued] of this session's messages waiting.
NowOffline offlineWith({int queued = 0, bool canRetry = true}) => NowOffline(
  label: 'Offline · server unreachable',
  queuedLabel: queued == 0 ? null : '$queued queued',
  canRetry: canRetry,
);
