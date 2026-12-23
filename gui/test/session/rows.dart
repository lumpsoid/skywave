import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/search_holder.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/session/shell_holder.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// A row of any kind, plain unless told otherwise.
TimelineRow anyRow(
  String key,
  RowKind kind,
  String text, {
  String? author,
  bool own = false,
  bool expandable = false,
  bool expanded = false,
  bool discardable = false,
  String? commandId,
  OutgoingView? outgoing,
  String? deliveryLabel,
  ToolFacts? tool,
  List<SectionView> sections = const [],
  List<MarkdownBlock> markdown = const [],
  bool readable = false,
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
  mark: mark,
  timeLabel: timeLabel,
  turnStart: turnStart,
  unreadRule: unreadRule,
  selectable: true,
  expandable: expandable,
  expanded: expanded,
  outgoing: outgoing,
  deliveryLabel: deliveryLabel,
  discardable: discardable,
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

const composerAt1 = ComposerView(
  text: '',
  cursorUtf16: 0,
  rev: 1,
  mode: ComposerModeView.agent,
  images: [],
  files: [],
  preparing: 0,
  microphone: false,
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
  canStop: canStop,
  stopLabel: stopLabel,
  usage: usage,
  rules: rules,
  rulesLabel: rulesLabel,
);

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
/// [frame], [work], [agent] and [safetyCheck] once the frame that sent it is
/// over, and records what the page [sent].
class FakeSession {
  FakeSession({
    SessionFrameView? frame,
    BackgroundWorkView? work,
    AgentSettingsView? agent,
    this.safetyCheck = safetyCheckOff,
  }) : frame = frame ?? frameWith(),
       work = work ?? workWith(),
       agent = agent ?? askAgent;

  SessionFrameView frame;
  BackgroundWorkView work;
  AgentSettingsView agent;
  SafetyCheckView safetyCheck;

  final sent = <SessionIntent>[];
  final epoch = ValueNotifier(0);
  final _shown = StreamController<SessionShown>.broadcast(sync: true);

  late final channel = SessionChannel(
    shown: _shown.stream,
    send: _onSent,
    epoch: epoch,
  );

  /// What the user asked for: all but the page's own `Open` and `Close`.
  List<SessionIntent> get asked => [
    for (final intent in sent)
      if (intent is! SessionIntentOpen && intent is! SessionIntentClose) intent,
  ];

  void _onSent(SessionIntent intent) {
    sent.add(intent);
    if (intent case SessionIntentOpen(:final sessionId)) {
      scheduleMicrotask(() => _show(sessionId));
    }
  }

  /// Sends the page as it changes; what is not given stays.
  void show({
    SessionFrameView? frame,
    BackgroundWorkView? work,
    AgentSettingsView? agent,
    SafetyCheckView? safetyCheck,
    String sessionId = 's1',
  }) {
    this.frame = frame ?? this.frame;
    this.work = work ?? this.work;
    this.agent = agent ?? this.agent;
    this.safetyCheck = safetyCheck ?? this.safetyCheck;
    _show(sessionId);
  }

  void fail(String message) => _shown.add(SessionShownFailed(message: message));

  void _show(String sessionId) => _shown.add(
    SessionShownPage(
      sessionId: sessionId,
      frame: frame,
      work: work,
      agent: agent,
      safetyCheck: safetyCheck,
    ),
  );
}

const _badges = {
  AgentState.idle: 'idle',
  AgentState.working: 'working',
  AgentState.awaitingApproval: 'approval',
  AgentState.errored: 'error',
  AgentState.stopped: 'stopped',
};

/// A session screen, idle unless told otherwise: a working agent's bar
/// runs, so a test showing one pumps rather than settles. Its view is the
/// composer's mode's unless [view] says (the hub's rule), and its tabs
/// follow [shellEnabled] and [screenEnabled]; none in a subagent's view.
/// [tasks] and [workLabel] are for the Now strip's count alone: the work
/// itself is [workWith]'s.
SessionScreen screenWith({
  ComposerView composer = composerAt1,
  List<SnippetView> snippets = const [],
  ApprovalPanel? approval,
  QuestionPanel? question,
  CreatePrompt? create,
  AgentState state = AgentState.idle,
  bool canInterrupt = true,
  bool interruptBusy = false,
  String? interruptRefusal,
  bool canClear = false,
  bool shellEnabled = false,
  bool screenEnabled = false,
  SessionViewKind? view,
  List<ContextRow> contexts = const [
    ContextRow(contextId: 'c1', label: 'start', current: true, canMove: false),
  ],
  String contextId = 'c1',
  String? viewingId,
  String? viewingHint,
  String? clearLabel,
  String? switchLabel,
  String? workLabel,
  List<TaskRow> tasks = const [],
  SubagentHeaderView? subagent,
  NowStep? step,
  String? usageLabel,
  NowOffline? offline,
}) => SessionScreen(
  sessionId: 's1',
  now: nowWith(
    state: state,
    canInterrupt: canInterrupt,
    interruptBusy: interruptBusy,
    interruptRefusal: interruptRefusal,
    subagent: subagent,
    tasks: tasks,
    workLabel: workLabel,
    step: step,
    usageLabel: usageLabel,
    offline: offline,
  ),
  canInterrupt: canInterrupt,
  interruptBusy: interruptBusy,
  // The hub words it as the strip's Stop does.
  interruptRefusal: interruptRefusal == null
      ? null
      : 'Stop failed: $interruptRefusal',
  canClear: canClear,
  contexts: contexts,
  contextId: contextId,
  viewingId: viewingId,
  viewingHint: viewingHint,
  clearLabel: clearLabel,
  switchLabel: switchLabel,
  composer: composer,
  snippets: snippets,
  approval: approval,
  question: question,
  subagent: subagent,
  create: create,
  view: subagent != null
      ? SessionViewKind.chat
      : view ??
            (composer.mode == ComposerModeView.shell
                ? SessionViewKind.shell
                : SessionViewKind.chat),
  tabs: [
    if (subagent == null) ...[
      const ViewTab(kind: SessionViewKind.chat, label: 'Chat'),
      if (shellEnabled || composer.mode == ComposerModeView.shell)
        const ViewTab(kind: SessionViewKind.shell, label: 'Shell'),
      if (screenEnabled)
        const ViewTab(kind: SessionViewKind.screen, label: 'Screen'),
    ],
  ],
);

/// The session page over [timeline], [shell] and [search], recording what
/// it sends. A test that changes what the page's channel shows, or looks at
/// what it asked for, gives its own [session].
Future<void> pumpSession(
  WidgetTester tester, {
  required SessionScreen screen,
  required TimelineHolder timeline,
  required List<GuiIntent> sent,
  FakeSession? session,
  SearchHolder? search,
  ShellHolder? shell,
  VoidCallback? onSearch,
  VoidCallback? onDetails,
  VoidCallback? onWorkdir,
  void Function(BlobTargetView target)? onCrop,
}) async {
  await tester.pumpWidget(
    MaterialApp(
      home: SessionPage(
        channel: (session ?? FakeSession()).channel,
        onTop: true,
        link: silentLink(),
        screen: screen,
        timeline: timeline,
        shell: shell,
        search: search,
        send: sent.add,
        onSearch: onSearch ?? () {},
        onDetails: onDetails ?? () {},
        onWorkdir: onWorkdir ?? () {},
        onCrop: onCrop ?? (_) {},
      ),
    ),
  );
  await tester.pumpAndSettle();
}

/// The Now strip the hub builds for a screen like [screenWith]'s: Stop
/// while there is a turn to interrupt (or, in a background subagent's
/// view, its task to stop), the background count while there are tasks.
NowStrip nowWith({
  AgentState state = AgentState.idle,
  bool canInterrupt = true,
  bool interruptBusy = false,
  String? interruptRefusal,
  SubagentHeaderView? subagent,
  List<TaskRow> tasks = const [],
  String? workLabel,
  NowStep? step,
  String? usageLabel,
  NowOffline? offline,
}) {
  final task = subagent?.taskId;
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
      label: interruptBusy
          ? 'Stopping…'
          : interruptRefusal == null
          ? 'Stop'
          : 'Stop failed: $interruptRefusal',
      keyHint: interruptBusy || interruptRefusal != null ? null : 'Ctrl+X',
      busy: interruptBusy,
      refused: interruptRefusal != null,
    );
  } else {
    stop = null;
  }
  return NowStrip(
    state: state,
    stateLabel: 'agent ${_badges[state]}',
    step: step,
    usageLabel: usageLabel,
    background: tasks.isEmpty
        ? null
        : NowBackground(count: tasks.length, label: workLabel ?? ''),
    stop: stop,
    offline: offline,
  );
}

/// The Now strip's offline view the hub sends while the link is down,
/// with [queued] of this session's messages waiting.
NowOffline offlineWith({int queued = 0, bool canRetry = true}) => NowOffline(
  label: 'Offline · server unreachable',
  queued: queued,
  queuedLabel: queued == 0 ? null : '$queued queued',
  retryLabel: 'Retry the link now',
  canRetry: canRetry,
);
