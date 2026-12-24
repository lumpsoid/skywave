import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/session/look.dart' show monoText;
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/settings/agent_login_panel.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:url_launcher/url_launcher.dart';

typedef SettingsChannel = PageChannel<SettingsShown, SettingsIntent>;

/// Settings, the most visited first:
/// - New sessions: the permission mode and safety check a new session
///   starts with, each saying what it does.
/// - Trusted commands: the safety rules the person trusts, each with a
///   remove button, and where to add one (D61).
/// - Alerts: the Notifications tile, which opens its page
///   ([NotificationsPage]), and Stay connected where offered (Android).
/// - Usage and data: the Usage and Storage tiles, which open those pages
///   (back returns here), and when tool details download (the blob policy).
/// - Server: its address, whose tile opens its addresses
///   ([ServerAddressesPage]) to reach it at another without re-pairing; the
///   link to it with its round trip; when the agent's login on it expires,
///   with Renew or Log in where the server offers a login from a device
///   ([AgentLoginPanel] below it); this device's id and the fingerprint,
///   each saying what to compare it with; and Re-pair.
/// - About: the version and the licenses.
///
/// It shows the latest settings Rust sent and sends what the user did.
class SettingsPage extends StatefulWidget {
  const SettingsPage({
    required this.channel,
    required this.link,
    required this.onBack,
    required this.onNotifications,
    required this.onRepair,
    required this.onServerAddresses,
    required this.onStorage,
    required this.onUsage,
    super.key,
  });

  final SettingsChannel channel;
  final AppBarLink link;
  final VoidCallback onBack;
  final VoidCallback onNotifications;

  /// Opens the pairing page, which says what pairing again drops.
  final VoidCallback onRepair;
  final VoidCallback onServerAddresses;
  final VoidCallback onStorage;
  final VoidCallback onUsage;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<SettingsShown> _subscription;

  /// The last settings Rust sent; null before the answer to `Open`.
  SettingsShownSettings? _settings;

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
    widget.channel.send(SettingsIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    SettingsIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(SettingsShown shown) => setState(() {
    switch (shown) {
      case SettingsShownFailed(:final message):
        _failure = message;
      case final SettingsShownSettings settings:
        _settings = settings;
    }
  });

  void _send(SettingsIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  /// Opens the agent's login page in a browser. A failure goes to Rust with
  /// the system's reason (none when it only says no app opens the page), and
  /// Rust answers with why.
  Future<void> _openLogin(String url) async {
    setState(() => _failure = null);
    String? reason;
    try {
      final uri = Uri.parse(url);
      if (await launchUrl(uri, mode: LaunchMode.externalApplication)) return;
    } on FormatException catch (error) {
      reason = error.message;
    } on Exception catch (error) {
      reason = '$error';
    }
    if (mounted) _send(SettingsIntentLoginNotOpened(reason: reason));
  }

  Future<void> _pickBlobPolicy(BlobPolicyView current) async {
    final picked = await _askBlobPolicy(context, current);
    if (picked == null || !mounted) return;
    _send(SettingsIntentSetBlobPolicy(policy: picked));
  }

  Future<void> _pickDefaultMode(SettingsShownSettings settings) async {
    final picked = await _askDefaultMode(context, settings);
    if (picked == null || !mounted) return;
    final option = picked.option;
    if (option != null && option.needsConfirmation) {
      final confirmed = await _confirmDefault(context, option);
      if (!confirmed || !mounted) return;
    }
    _send(SettingsIntentSetDefaultMode(mode: option?.mode));
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(title: const Text('Settings'), link: widget.link),
        actions: [ApprovalsButton(link: widget.link)],
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            Expanded(
              child: ListView(
                children: [
                  if (_settings case final settings?) ..._tiles(settings),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _tiles(SettingsShownSettings screen) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return [
      const _Section('New sessions'),
      ListTile(
        key: const Key('default-mode'),
        leading: const Icon(Icons.shield_outlined),
        title: const Text('Permission mode'),
        subtitle: Text(screen.defaultModeLabel),
        trailing: const Icon(Icons.chevron_right),
        onTap: () => _pickDefaultMode(screen),
      ),
      SwitchListTile(
        key: const Key('default-safety-check'),
        secondary: const Icon(Icons.fact_check_outlined),
        title: const Text('Safety check'),
        subtitle: const Text(
          "Shell commands that only read files in the session's "
          'folder, and the trusted commands below, run without asking',
        ),
        value: screen.safetyCheck,
        onChanged: (on) => _send(SettingsIntentSetSafetyCheck(on: on)),
      ),
      const _Section('Trusted commands'),
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
        child: Text(
          screen.rules.isEmpty
              ? 'None yet. In every session with the safety check on, '
                    'a trusted command runs without asking. To trust '
                    'one, pick "Trust command…" in a shell command\'s '
                    'menu, or "Trust…" on its approval.'
              : 'In every session with the safety check on, these run '
                    'without asking.',
          key: const Key('safety-rules-note'),
          style: muted,
        ),
      ),
      // Keyed by position: two rules can share a label.
      for (final (index, rule) in screen.rules.indexed)
        ListTile(
          key: Key('safety-rule-$index'),
          leading: const Icon(Icons.verified_user_outlined),
          title: Text(rule.label, style: monoText),
          subtitle: switch (rule.pending) {
            final pending? => Text(pending),
            null => null,
          },
          trailing: switch (rule.refused) {
            // A failed change is dismissed, not removed.
            final refused? => IconButton(
              key: Key('dismiss-safety-rule-$index'),
              icon: const Icon(Icons.close),
              tooltip: 'Dismiss',
              onPressed: () =>
                  _send(SettingsIntentDismissChange(commandId: refused)),
            ),
            null => IconButton(
              key: Key('remove-safety-rule-$index'),
              icon: const Icon(Icons.close),
              tooltip: 'Stop trusting this command',
              onPressed: rule.canRemove
                  ? () => _send(SettingsIntentStopTrusting(words: rule.words))
                  : null,
            ),
          },
        ),
      const _Section('Alerts'),
      ListTile(
        key: const Key('notifications'),
        leading: const Icon(Icons.notifications_outlined),
        title: const Text('Notifications'),
        subtitle: Text(screen.notificationsLabel),
        trailing: const Icon(Icons.chevron_right),
        onTap: widget.onNotifications,
      ),
      if (screen.stayConnected case final on?)
        SwitchListTile(
          key: const Key('stay-connected'),
          secondary: const Icon(Icons.sync),
          title: const Text('Stay connected'),
          subtitle: const Text(
            'Keeps the connection open while the app is in the '
            'background, so approval alerts arrive. Shows an ongoing '
            'notification.',
          ),
          value: on,
          onChanged: (value) =>
              _send(SettingsIntentSetStayConnected(on: value)),
        ),
      const _Section('Usage and data'),
      ListTile(
        key: const Key('usage'),
        leading: const Icon(Icons.bar_chart),
        title: const Text('Usage'),
        subtitle: const Text('Cost and tokens across sessions'),
        trailing: const Icon(Icons.chevron_right),
        onTap: widget.onUsage,
      ),
      ListTile(
        key: const Key('storage'),
        leading: const Icon(Icons.storage),
        title: const Text('Server storage'),
        subtitle: const Text("Space the server's data takes on its disk"),
        trailing: const Icon(Icons.chevron_right),
        onTap: widget.onStorage,
      ),
      ListTile(
        key: const Key('blob-policy'),
        leading: const Icon(Icons.download_outlined),
        title: const Text('Download tool details'),
        subtitle: Text(
          screen.blobPolicyLabel,
          key: const Key('blob-policy-label'),
        ),
        trailing: const Icon(Icons.chevron_right),
        onTap: () => _pickBlobPolicy(screen.blobPolicy),
      ),
      const _Section('Server'),
      switch (screen.serverAddresses) {
        final addresses? => ListTile(
          key: const Key('server-addresses'),
          leading: const Icon(Icons.dns),
          title: const Text('Server'),
          subtitle: Text('${screen.server}\n$addresses'),
          trailing: const Icon(Icons.chevron_right),
          onTap: widget.onServerAddresses,
        ),
        null => ListTile(
          leading: const Icon(Icons.dns),
          title: const Text('Server'),
          subtitle: Text(screen.server),
        ),
      },
      ConnectionTile(link: widget.link),
      if (screen.loginExpiry case final expiry?)
        ListTile(
          key: const Key('agent-login'),
          leading: const Icon(Icons.key),
          title: const Text('Agent login'),
          subtitle: Text(expiry),
          trailing: switch (screen.login) {
            final login? when login.offered => OutlinedButton(
              key: const Key('agent-log-in'),
              onPressed: login.canStart
                  ? () => _send(const SettingsIntentStartLogin())
                  : null,
              child: Text(login.startLabel),
            ),
            _ => null,
          },
        ),
      if (screen.login case final login?)
        AgentLoginPanel(
          key: const Key('agent-login-panel'),
          login: login,
          send: _send,
          onOpen: (url) => unawaited(_openLogin(url)),
        ),
      ListTile(
        leading: const Icon(Icons.devices),
        title: const Text('This device'),
        subtitle: _Detail(
          value: SelectableText(screen.device),
          note: 'Its id, as `skywaved devices list` shows it',
          style: muted,
        ),
      ),
      if (screen.fingerprint case final fingerprint?)
        ListTile(
          leading: const Icon(Icons.fingerprint),
          title: const Text('Server fingerprint'),
          subtitle: _Detail(
            value: SelectableText(fingerprint, style: monoText),
            note: 'Matches the CA fingerprint `skywaved pair` prints',
            style: muted,
          ),
        ),
      ListTile(
        key: const Key('re-pair'),
        leading: Icon(Icons.qr_code, color: theme.colorScheme.error),
        title: Text(
          'Re-pair',
          style: TextStyle(color: theme.colorScheme.error),
        ),
        subtitle: const Text(
          "Pair with another server. Drops this device's sessions, "
          'drafts and unsent messages.',
        ),
        onTap: widget.onRepair,
      ),
      const _Section('About'),
      ListTile(
        key: const Key('version'),
        leading: const Icon(Icons.info_outline),
        title: const Text('Version'),
        subtitle: SelectableText(screen.version),
      ),
      ListTile(
        key: const Key('licenses'),
        leading: const Icon(Icons.description_outlined),
        title: const Text('Licenses'),
        onTap: () => showLicensePage(
          context: context,
          applicationName: 'Skywave',
          applicationVersion: screen.version,
        ),
      ),
    ];
  }
}

/// A value to read or copy, with a muted line under it saying what to
/// compare it with.
class _Detail extends StatelessWidget {
  const _Detail({required this.value, required this.note, this.style});

  final Widget value;
  final String note;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      value,
      Text(note, style: style),
    ],
  );
}

/// The link to the server as Rust says it, `Connected · 12 ms` while
/// online. The latency changes on every ping, so only this tile listens.
class ConnectionTile extends StatelessWidget {
  const ConnectionTile({required this.link, super.key});

  final AppBarLink link;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: link.shown,
      builder: (context, _) => ListTile(
        leading: Icon(
          link.shown.value?.state == LinkState.online
              ? Icons.link
              : Icons.link_off,
        ),
        title: const Text('Connection'),
        subtitle: Text(
          link.shown.value?.connectionLabel ?? 'Not known yet',
          key: const Key('connection-label'),
        ),
      ),
    );
  }
}

/// Picks when tool details (blobs) download, each choice saying what it
/// costs. `null` when dismissed.
Future<BlobPolicyView?> _askBlobPolicy(
  BuildContext context,
  BlobPolicyView policy,
) {
  return showDialog<BlobPolicyView>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Download tool details'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Padding(
              padding: EdgeInsets.fromLTRB(24, 0, 24, 8),
              child: Text(
                "A tool's details are its full input and output, such as a "
                "command's whole output. Sessions show without them; changes "
                'and files always download when you open them.',
              ),
            ),
            _defaultChoice(
              context,
              key: const Key('blob-policy-on-demand'),
              label: 'When opened',
              detail:
                  'Saves data and space; opening one needs a connection '
                  'the first time',
              current: policy == BlobPolicyView.onDemand,
              warn: false,
              onTap: () => Navigator.of(context).pop(BlobPolicyView.onDemand),
            ),
            _defaultChoice(
              context,
              key: const Key('blob-policy-eager'),
              label: 'Right away',
              detail: 'Ready offline; uses more data and disk',
              current: policy == BlobPolicyView.eager,
              warn: false,
              onTap: () => Navigator.of(context).pop(BlobPolicyView.eager),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Close'),
        ),
      ],
    ),
  );
}

/// Lists the modes a new session can start in, the agent's own first; a
/// pick is the default for sessions started from now on. `option: null` is
/// the agent's own, `null` a dismissed dialog.
Future<({DefaultModeView? option})?> _askDefaultMode(
  BuildContext context,
  SettingsShownSettings settings,
) {
  return showDialog<({DefaultModeView? option})>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Permission mode for new sessions'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _defaultChoice(
              context,
              key: const Key('default-mode-none'),
              label: "The agent's own",
              detail: 'Whatever the agent starts in',
              current: settings.defaultMode == null,
              warn: false,
              onTap: () => Navigator.of(context).pop((option: null)),
            ),
            for (final option in settings.modes)
              _defaultChoice(
                context,
                key: Key('default-mode-${option.mode.name}'),
                label: option.label,
                detail: option.detail,
                current: option.current,
                warn: option.needsConfirmation,
                onTap: () => Navigator.of(context).pop((option: option)),
              ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Close'),
        ),
      ],
    ),
  );
}

/// One choice in a picker, the current one checked. A mode that lets every
/// tool run unasked is shown in the error colour, as the session picker
/// shows it.
ListTile _defaultChoice(
  BuildContext context, {
  required Key key,
  required String label,
  required String detail,
  required bool current,
  required bool warn,
  required VoidCallback onTap,
}) {
  return ListTile(
    key: key,
    contentPadding: const EdgeInsets.symmetric(horizontal: 24),
    selected: current,
    leading: Icon(current ? Icons.check_circle : Icons.circle_outlined),
    title: Text(
      label,
      style: warn
          ? TextStyle(color: Theme.of(context).colorScheme.error)
          : null,
    ),
    subtitle: Text(detail),
    onTap: onTap,
  );
}

/// Asks once more before a default mode that lets every tool run unasked.
Future<bool> _confirmDefault(
  BuildContext context,
  DefaultModeView option,
) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) {
      final scheme = Theme.of(context).colorScheme;
      return AlertDialog(
        icon: Icon(Icons.warning_amber_rounded, color: scheme.error),
        title: Text('Start new sessions in ${option.label}?'),
        content: Text(
          '${option.label}: ${option.detail}. '
          'Nothing the agent runs waits for an approval.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: scheme.error,
              foregroundColor: scheme.onError,
            ),
            onPressed: () => Navigator.of(context).pop(true),
            child: Text('Start in ${option.label}'),
          ),
        ],
      );
    },
  );
  return confirmed ?? false;
}

class _Section extends StatelessWidget {
  const _Section(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 20, 16, 8),
      child: Text(
        text,
        style: theme.textTheme.titleSmall?.copyWith(
          color: theme.colorScheme.primary,
        ),
      ),
    );
  }
}
