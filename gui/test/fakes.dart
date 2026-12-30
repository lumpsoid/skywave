import 'package:flutter/foundation.dart';
import 'package:skywave_gui/effects/alerts.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Records every effect it is asked to carry out, as `kind: text`.
class FakeEffectSink implements EffectSink, AlertSink {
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
  void backgroundService({required bool run}) =>
      done.add('background: ${run ? 'run' : 'stop'}');
}

/// Link failures for a page the test doesn't drive: none is answered.
LinkFailures silentLinks() =>
    LinkFailures(report: (_) {}, failure: ValueNotifier(null));

/// A channel for a page the test doesn't drive: it never shows anything and
/// drops what is sent.
PageChannel<Shown, Intent> silentChannel<Shown, Intent>() => PageChannel(
  shown: const Stream.empty(),
  send: (_) {},
  epoch: ValueNotifier(0),
);

/// Every page's channel, silent but for [session] and its [timeline].
PageChannels silentChannels({
  PageChannel<SessionShown, SessionIntent>? session,
  Stream<TimelineShown>? timeline,
}) => PageChannels(
  approvals: silentChannel(),
  crop: silentChannel(),
  link: silentChannel(),
  notifications: silentChannel(),
  pairing: silentChannel(),
  search: silentChannel(),
  serverAddresses: silentChannel(),
  session: session ?? silentChannel(),
  sessionInfo: silentChannel(),
  sessions: silentChannel(),
  settings: silentChannel(),
  storage: silentChannel(),
  timeline: timeline ?? const Stream.empty(),
  usage: silentChannel(),
  usageLimits: silentChannel(),
  workdir: silentChannel(),
  workdirText: const Stream.empty(),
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
  offers: const RowOffers(
    copy: CopyOffer.text,
    copyCall: false,
    snippet: false,
    recreate: false,
  ),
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
      offers: const RowOffers(
        copy: CopyOffer.text,
        copyCall: false,
        snippet: true,
        recreate: false,
      ),
      sections: const [],
      images: const [],
      files: const [],
      canResendReplacing: false,
    );

/// What the settings page shows, unpaired and with nothing changed but what
/// is given.
SettingsShownSettings settingsShown({
  List<DefaultModeView> modes = const [],
  PermissionModeView? defaultMode,
  String defaultModeLabel = "the agent's own",
  List<TrustedCommandView> rules = const [],
  String rulesNote = 'Rules note',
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
  rulesNote: rulesNote,
  notificationsLabel: notificationsLabel,
  stayConnected: stayConnected,
  blobPolicy: BlobPolicyView.onDemand,
  server: server,
  serverAddresses: serverAddresses,
  device: 'dev-1',
  fingerprint: fingerprint,
  loginExpiry: loginExpiry,
  login: login,
  version: '0.1.0 (abc1234)',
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
