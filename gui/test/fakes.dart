import 'package:flutter/foundation.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/holders.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Records every effect it is asked to carry out, as `kind: text`.
class FakeEffectSink implements EffectSink {
  final done = <String>[];

  @override
  void notify({
    required int id,
    required String title,
    required String body,
    required NotifyKind kind,
    String? sessionId,
  }) => done.add('notify $id ${kind.name}: $body ($sessionId)');

  @override
  void dismiss(int id) => done.add('dismiss $id');

  @override
  void copy(String text) => done.add('copy: $text');

  @override
  void openFile(String path) => done.add('open: $path');

  @override
  void openFileAs(String path, String name) => done.add('open as $name: $path');

  @override
  void notice(String text) => done.add('notice: $text');

  @override
  void error(String text) => done.add('error: $text');

  @override
  void backgroundService({required bool run}) =>
      done.add('background: ${run ? 'run' : 'stop'}');
}

/// Holders that are never connected: tests feed them with `apply`.
Holders fakeHolders([EffectSink? effects]) =>
    Holders(effects: effects ?? FakeEffectSink());

/// A channel for a page the test doesn't drive: it never shows anything and
/// drops what is sent.
PageChannel<Shown, Intent> silentChannel<Shown, Intent>() => PageChannel(
  shown: const Stream.empty(),
  send: (_) {},
  epoch: ValueNotifier(0),
);

/// Every page's channel, silent.
PageChannels silentChannels() => PageChannels(
  link: silentChannel(),
  notifications: silentChannel(),
  pairing: silentChannel(),
  serverAddresses: silentChannel(),
  sessions: silentChannel(),
  settings: silentChannel(),
  usage: silentChannel(),
  usageLimits: silentChannel(),
  worktrees: silentChannel(),
);

/// The link for a page's app bar: [shown], or nothing said yet.
AppBarLink silentLink([LinkShownLink? shown]) =>
    AppBarLink(shown: ValueNotifier(shown), onRetry: () {}, onApprovals: () {});

/// A link in [state] with nothing else to say but what is given.
LinkShownLink link(
  LinkState state, {
  String? statusLabel,
  String connectionLabel = '',
  bool canRetry = false,
  LinkBannerView? banner,
  ApprovalsElsewhereView? elsewhere,
  RepairNoticeView? repair,
}) => LinkShownLink(
  state: state,
  statusLabel: statusLabel,
  connectionLabel: connectionLabel,
  canRetry: canRetry,
  banner: banner,
  elsewhere: elsewhere,
  repair: repair,
);

/// A banner with [stopped], [loggedOut] and [login] as its lines.
LinkBannerView linkBanner({
  String? stopped,
  String? loggedOut,
  String? login,
  bool canRetry = false,
  bool canReset = false,
}) => LinkBannerView(
  stoppedLabel: stopped,
  loggedOutLabel: loggedOut,
  loginLabel: login,
  canRetry: canRetry,
  canResetReplica: canReset,
);

/// A plain agent message row keyed [key].
TimelineRow row(String key, String text) => TimelineRow(
  key: key,
  kind: RowKind.agentMessage,
  author: 'agent',
  own: false,
  text: text,
  markdown: const [],
  readable: false,
  turnStart: false,
  unreadRule: false,
  selectable: true,
  expandable: false,
  expanded: false,
  discardable: false,
  sections: const [],
  images: const [],
  files: const [],
  canResendReplacing: false,
);

/// An own message, pending or logged.
TimelineRow message(String key, String text, {required bool pending}) =>
    TimelineRow(
      key: key,
      kind: pending ? RowKind.pendingMessage : RowKind.userMessage,
      author: 'you',
      own: true,
      text: text,
      markdown: const [],
      readable: false,
      turnStart: true,
      unreadRule: false,
      selectable: true,
      expandable: false,
      expanded: false,
      discardable: pending,
      sections: const [],
      images: const [],
      files: const [],
      canResendReplacing: false,
    );

const _composer = ComposerView(
  text: '',
  cursorUtf16: 0,
  rev: 1,
  mode: ComposerModeView.agent,
  images: [],
  files: [],
  preparing: 0,
  microphone: false,
);

/// An agent that has not said its mode, model or effort yet.
const unknownAgent = AgentSettingsView(
  modeLabel: 'mode unknown',
  modelLabel: 'model unknown',
  effortLabel: 'effort unknown',
  pillLabel: 'mode unknown · model unknown',
  pillShort: 'model unknown',
  modes: [],
  models: [],
  efforts: [],
);

ScreenUpdate unpairedScreen() =>
    const ScreenUpdate(screen: ScreenViewUnpaired(), canGoBack: false);

ScreenUpdate listScreen() =>
    const ScreenUpdate(screen: ScreenViewSessionList(), canGoBack: false);

/// The storage page, still a screen of Rust's, before any report.
ScreenUpdate storageScreen({bool canGoBack = true}) => ScreenUpdate(
  screen: const ScreenViewStorage(
    grouping: StorageGroupingView.sessions,
    totals: [],
    rows: [],
    serverKinds: [],
    serverReclaiming: false,
    deviceTotals: [],
    deviceKinds: [],
    deviceReclaiming: false,
  ),
  canGoBack: canGoBack,
);

/// What the settings page shows, unpaired and with nothing changed but what
/// is given.
SettingsShownSettings settingsShown({
  List<DefaultModeView> modes = const [],
  PermissionModeView? defaultMode,
  String defaultModeLabel = "the agent's own",
  List<TrustedCommandView> rules = const [],
  String notificationsLabel = 'On',
  bool? stayConnected,
  String server = 'not paired',
  String? serverAddresses,
  String? fingerprint,
  String? loginExpiry,
  LoginPanelView? login,
}) => SettingsShownSettings(
  modes: modes,
  defaultMode: defaultMode,
  defaultModeLabel: defaultModeLabel,
  safetyCheck: false,
  rules: rules,
  notificationsLabel: notificationsLabel,
  stayConnected: stayConnected,
  blobPolicy: BlobPolicyView.onDemand,
  blobPolicyLabel: "A tool's blob downloads when you expand it.",
  server: server,
  serverAddresses: serverAddresses,
  device: 'dev-1',
  fingerprint: fingerprint,
  loginExpiry: loginExpiry,
  login: login,
  version: '0.1.0 (abc1234)',
);

/// The main view's one tab while the server runs no shell nor screens.
const _chatTab = ViewTab(kind: SessionViewKind.chat, label: 'Chat');

const _headings = StopHeadings(
  stopAgent: 'Stop the agent?',
  newContext: 'Start a new context?',
  switchContext: 'Switch context?',
  moveContext: 'Move this context to a new session?',
  stopTask: 'Stop this subagent?',
);

/// The session `s1`, in the view of [subagent] if given; its composer
/// is always the one it opened with (rev 1, empty).
ScreenUpdate sessionScreen({SubagentHeaderView? subagent}) => ScreenUpdate(
  screen: ScreenViewSession(
    session: SessionScreen(
      sessionId: 's1',
      title: 'work',
      state: AgentState.idle,
      badgeLabel: 'idle',
      now: NowStrip(
        state: AgentState.idle,
        stateLabel: 'agent idle',
        stop: switch (subagent?.taskId) {
          final task? => NowStop(
            target: StopTargetTask(taskId: task),
            label: 'Stop subagent',
            busy: false,
            refused: false,
          ),
          null => null,
        },
      ),
      canInterrupt: false,
      interruptBusy: false,
      canClear: false,
      view: SessionViewKind.chat,
      tabs: subagent == null ? const [_chatTab] : const [],
      stopHeadings: _headings,
      tasks: const [],
      schedules: const [],
      workEmptyLabel: 'Nothing is running in the background.',
      contexts: const [
        ContextRow(
          contextId: 'c1',
          label: 'start',
          current: true,
          canMove: false,
        ),
      ],
      contextId: 'c1',
      rules: const [],
      agent: unknownAgent,
      safetyCheck: const SafetyCheckView(
        label: 'safety check off',
        turnOn: true,
        on: false,
        pending: false,
      ),
      usage: const [],
      composer: _composer,
      snippets: const [],
      subagent: subagent,
    ),
  ),
  canGoBack: true,
);

/// A subagent's header: its `Agent` call is [call].
SubagentHeaderView subagentHeader(
  String call, {
  String title = 'Explore sync',
  String? taskId,
}) => SubagentHeaderView(
  call: call,
  title: title,
  trail: 'work',
  statusLabel: 'running · 3 steps · Write src/sync.rs',
  live: true,
  taskId: taskId,
);
