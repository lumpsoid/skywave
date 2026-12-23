import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/session/look.dart' show monoText;
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/settings/agent_login_panel.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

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
class SettingsPage extends StatelessWidget {
  const SettingsPage({
    required this.screen,
    required this.link,
    required this.send,
    required this.onNotifications,
    this.canGoBack = false,
    super.key,
  });

  final ScreenViewSettings screen;
  final AppBarLink link;
  final bool canGoBack;
  final SendIntent send;
  final VoidCallback onNotifications;

  /// What the Notifications tile says: `Off` when `all` is off, `On` when
  /// every kind is on, else `Some off`.
  static String _notificationsLabel(NotificationsView view) => switch (view) {
    NotificationsView(all: false) => 'Off',
    NotificationsView(approvals: true, idle: true, shell: true) => 'On',
    _ => 'Some off',
  };

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return Scaffold(
      appBar: AppBar(
        leading: backButton(
          canGoBack: canGoBack,
          onBack: () => send.act(const ActionIntentBack()),
        ),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: link),
        title: LinkTitle(title: const Text('Settings'), link: link),
        actions: [ApprovalsButton(link: link)],
      ),
      body: ReadableWidth(
        child: ListView(
          children: [
            const _Section('New sessions'),
            ListTile(
              key: const Key('default-mode'),
              leading: const Icon(Icons.shield_outlined),
              title: const Text('Permission mode'),
              subtitle: Text(screen.defaultModeLabel),
              trailing: const Icon(Icons.chevron_right),
              onTap: () => _pickDefaultMode(context, screen, send),
            ),
            SwitchListTile(
              key: const Key('default-safety-check'),
              secondary: const Icon(Icons.fact_check_outlined),
              title: const Text('Safety check'),
              subtitle: const Text(
                "Shell commands that only read files in the session's "
                'folder, and the trusted commands below, run without asking',
              ),
              value: screen.defaultSafetyCheck,
              onChanged: (on) =>
                  send.act(ActionIntentSetDefaultSafetyCheck(on: on)),
            ),
            const _Section('Trusted commands'),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
              child: Text(
                screen.safetyRules.isEmpty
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
            for (final (index, rule) in screen.safetyRules.indexed)
              ListTile(
                key: Key('safety-rule-$index'),
                leading: const Icon(Icons.verified_user_outlined),
                title: Text(rule.label, style: monoText),
                subtitle: switch (rule.pending) {
                  final pending? => Text(pending),
                  null => null,
                },
                trailing: switch (rule.discard) {
                  // A failed change is dismissed, not removed.
                  final discard? => IconButton(
                    key: Key('dismiss-safety-rule-$index'),
                    icon: const Icon(Icons.close),
                    tooltip: 'Dismiss',
                    onPressed: () =>
                        send.act(ActionIntentDiscard(commandId: discard)),
                  ),
                  null => IconButton(
                    key: Key('remove-safety-rule-$index'),
                    icon: const Icon(Icons.close),
                    tooltip: 'Stop trusting this command',
                    onPressed: rule.on
                        ? () => send.act(
                            ActionIntentSetSafetyRule(
                              sessionId: rule.sessionId,
                              words: rule.words,
                              on: false,
                            ),
                          )
                        : null,
                  ),
                },
              ),
            const _Section('Alerts'),
            ListTile(
              key: const Key('notifications'),
              leading: const Icon(Icons.notifications_outlined),
              title: const Text('Notifications'),
              subtitle: Text(_notificationsLabel(screen.notifications)),
              trailing: const Icon(Icons.chevron_right),
              onTap: onNotifications,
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
                    send(GuiIntentSetStayConnected(on: value)),
              ),
            const _Section('Usage and data'),
            ListTile(
              key: const Key('usage'),
              leading: const Icon(Icons.bar_chart),
              title: const Text('Usage'),
              subtitle: const Text('Cost and tokens across sessions'),
              trailing: const Icon(Icons.chevron_right),
              onTap: () =>
                  send.act(const ActionIntentNavigate(route: RouteView.usage)),
            ),
            ListTile(
              key: const Key('storage'),
              leading: const Icon(Icons.storage),
              title: const Text('Server storage'),
              subtitle: const Text("Space the server's data takes on its disk"),
              trailing: const Icon(Icons.chevron_right),
              onTap: () => send.act(
                const ActionIntentNavigate(route: RouteView.storage),
              ),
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
              onTap: () => _pickBlobPolicy(context, screen, send),
            ),
            const _Section('Server'),
            switch (screen.serverAddresses) {
              final addresses? => ListTile(
                key: const Key('server-addresses'),
                leading: const Icon(Icons.dns),
                title: const Text('Server'),
                subtitle: Text('${screen.server}\n$addresses'),
                trailing: const Icon(Icons.chevron_right),
                onTap: () => send.act(
                  const ActionIntentNavigate(route: RouteView.serverAddresses),
                ),
              ),
              null => ListTile(
                leading: const Icon(Icons.dns),
                title: const Text('Server'),
                subtitle: Text(screen.server),
              ),
            },
            ConnectionTile(link: link),
            if (screen.agentLogin case final expiry?)
              ListTile(
                key: const Key('agent-login'),
                leading: const Icon(Icons.key),
                title: const Text('Agent login'),
                subtitle: Text(expiry),
                trailing: switch (screen.login) {
                  final login? when login.canLogIn => OutlinedButton(
                    key: const Key('agent-log-in'),
                    onPressed: login.canStart
                        ? () => send.act(const ActionIntentStartAgentLogin())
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
                send: send,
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
              onTap: () async {
                final yes = await confirmIrreversible(
                  context,
                  question:
                      'Re-pair this device? Pairing with another server '
                      "drops this device's sessions, drafts and messages "
                      'not sent yet.',
                  action: 'Re-pair',
                );
                if (yes) {
                  send.act(
                    const ActionIntentNavigate(route: RouteView.pairing),
                  );
                }
              },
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
          ],
        ),
      ),
    );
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
/// costs. A dismissed dialog (`null`) sends nothing.
Future<void> _pickBlobPolicy(
  BuildContext context,
  ScreenViewSettings screen,
  SendIntent send,
) async {
  final picked = await showDialog<BlobPolicyChoice>(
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
              current: screen.blobPolicy == BlobPolicyView.onDemand,
              warn: false,
              onTap: () => Navigator.of(context).pop(BlobPolicyChoice.onDemand),
            ),
            _defaultChoice(
              context,
              key: const Key('blob-policy-eager'),
              label: 'Right away',
              detail: 'Ready offline; uses more data and disk',
              current: screen.blobPolicy == BlobPolicyView.eager,
              warn: false,
              onTap: () => Navigator.of(context).pop(BlobPolicyChoice.eager),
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
  if (picked == null) return;
  send.act(ActionIntentSetBlobPolicy(policy: picked));
}

/// Lists the modes a new session can start in, the agent's own first; a
/// pick sets the default for sessions started from now on. A mode that lets
/// every tool run unasked is confirmed first. The dialog pops `option: null`
/// for the agent's own, so a dismissed dialog (`null`) sends nothing.
Future<void> _pickDefaultMode(
  BuildContext context,
  ScreenViewSettings screen,
  SendIntent send,
) async {
  final picked = await showDialog<({ModeOption? option})>(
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
              current: screen.defaultMode == null,
              warn: false,
              onTap: () => Navigator.of(context).pop((option: null)),
            ),
            for (final option in screen.defaultModes)
              _defaultChoice(
                context,
                key: Key('default-mode-${option.mode.name}'),
                label: option.label,
                detail: option.detail,
                current: screen.defaultMode == option.mode,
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
  if (picked == null || !context.mounted) return;
  final option = picked.option;
  if (option != null &&
      option.needsConfirmation &&
      !await _confirmDefault(context, option)) {
    return;
  }
  send.act(ActionIntentSetDefaultMode(mode: option?.mode));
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
Future<bool> _confirmDefault(BuildContext context, ModeOption option) async {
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
