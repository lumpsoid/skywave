import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The refusals of the agent settings this page asked for, one a line,
/// or `null` for none: the pill turns red with them.
String? agentSettingsRefusal(SessionShownPage settings) {
  final refusals = [
    ?settings.agent.modeRefusal,
    ?settings.agent.modelRefusal,
    ?settings.agent.effortRefusal,
    ?settings.safetyCheck.refusal,
  ];
  return refusals.isEmpty ? null : refusals.join('\n');
}

/// The composer's settings pill: how the agent treats the next message
/// (mode, model and effort; model and effort on a phone), a safety-off
/// icon in the warning colour while the safety check is off, and the
/// error colour while a switch is refused. A tap opens the agent settings.
class AgentSettingsPill extends StatelessWidget {
  const AgentSettingsPill({
    required this.settings,
    required this.onPressed,
    super.key,
  });

  final SessionShownPage settings;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final agent = settings.agent;
    final refusal = agentSettingsRefusal(settings);
    final color = refusal == null
        ? theme.colorScheme.onSurfaceVariant
        : theme.colorScheme.error;
    final label = isCompact(context) ? agent.pillShort : agent.pillLabel;
    final safetyOff = !settings.safetyCheck.on;
    // A screen reader hears the settings in full, the safety check's state
    // and any refusal as one button.
    return Tooltip(
      message: refusal ?? 'Agent settings',
      excludeFromSemantics: true,
      child: InkWell(
        key: const Key('agent-settings'),
        borderRadius: BorderRadius.circular(kMinInteractiveDimension / 2),
        onTap: onPressed,
        child: Semantics(
          button: true,
          label: [
            'Agent settings: ${agent.pillLabel}',
            if (safetyOff) settings.safetyCheck.label,
            if (refusal case final refusal?) 'refused: $refusal',
          ].join(', '),
          excludeSemantics: true,
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              minHeight: kMinInteractiveDimension,
            ),
            child: Center(
              widthFactor: 1,
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 10),
                height: 30,
                decoration: BoxDecoration(
                  color: refusal == null
                      ? theme.colorScheme.surfaceContainerHighest
                      : theme.colorScheme.errorContainer,
                  borderRadius: BorderRadius.circular(15),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (refusal != null) ...[
                      Icon(Icons.error_outline, size: 14, color: color),
                      const SizedBox(width: 4),
                    ],
                    Flexible(
                      child: Text(
                        label,
                        style: theme.textTheme.labelMedium!.copyWith(
                          color: color,
                        ),
                        maxLines: 1,
                        softWrap: false,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    if (safetyOff) ...[
                      const SizedBox(width: 6),
                      Icon(
                        Icons.remove_moderator_outlined,
                        key: const Key('agent-settings-safety-off'),
                        size: 14,
                        color: colors.warning,
                      ),
                    ],
                    const SizedBox(width: 2),
                    Icon(Icons.arrow_drop_down, size: 18, color: color),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The agent settings, for the next message and those after it: the
/// permission mode, the model, the effort, the safety check and the rules
/// granted here. Each row says its setting and any refusal in the error
/// colour; a tap runs [onLeave] (the sheet closes) and then the setting's
/// callback. The rules, still the head's, are [screen]'s; their dialog opens
/// over [page], whose context outlives the sheet.
class AgentSettingsSheet extends StatelessWidget {
  const AgentSettingsSheet({
    required this.settings,
    required this.screen,
    required this.onMode,
    required this.onModel,
    required this.onEffort,
    required this.onSafetyCheck,
    required this.page,
    required this.onLeave,
    super.key,
  });

  final SessionShownPage settings;
  final SessionScreen screen;
  final VoidCallback onMode;
  final VoidCallback onModel;
  final VoidCallback onEffort;
  final VoidCallback onSafetyCheck;
  final BuildContext page;
  final VoidCallback onLeave;

  void _showRules() {
    showDialog<void>(
      context: page,
      builder: (context) => AlertDialog(
        title: Text(screen.rulesLabel ?? 'Rules'),
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              for (final rule in screen.rules)
                ListTile(
                  dense: true,
                  contentPadding: EdgeInsets.zero,
                  leading: const Icon(Icons.verified_outlined),
                  title: Text(rule),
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

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final error = theme.colorScheme.error;
    final agent = settings.agent;
    final check = settings.safetyCheck;
    VoidCallback leaving(VoidCallback action) => () {
      onLeave();
      action();
    };
    Widget subtitle(String value, String? refusal) => Text.rich(
      TextSpan(
        children: [
          TextSpan(text: value),
          if (refusal != null)
            TextSpan(
              text: '\n$refusal',
              style: TextStyle(color: error),
            ),
        ],
      ),
    );
    Widget setting({
      required Key key,
      required IconData icon,
      required String title,
      required String value,
      required String? refusal,
      required VoidCallback onTap,
    }) => ListTile(
      key: key,
      leading: Icon(
        refusal == null ? icon : Icons.error_outline,
        color: refusal == null ? null : error,
      ),
      title: Text(title),
      subtitle: subtitle(value, refusal),
      onTap: leaving(onTap),
    );

    return SingleChildScrollView(
      padding: const EdgeInsets.only(bottom: 16),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          setting(
            key: const Key('agent-settings-mode'),
            icon: Icons.shield_outlined,
            title: 'Permission mode',
            value: agent.modeLabel,
            refusal: agent.modeRefusal,
            onTap: onMode,
          ),
          setting(
            key: const Key('agent-settings-model'),
            icon: Icons.memory,
            title: 'Model',
            value: agent.modelLabel,
            refusal: agent.modelRefusal,
            onTap: onModel,
          ),
          setting(
            key: const Key('agent-settings-effort'),
            icon: Icons.psychology_outlined,
            title: 'Effort',
            value: agent.effortLabel,
            refusal: agent.effortRefusal,
            onTap: onEffort,
          ),
          // Turning it on or off asks first: the dialog sends the switch.
          SwitchListTile(
            key: const Key('agent-settings-safety'),
            secondary: Icon(
              check.refusal != null
                  ? Icons.error_outline
                  : check.on
                  ? Icons.health_and_safety
                  : Icons.health_and_safety_outlined,
              color: check.refusal == null ? null : error,
            ),
            title: const Text('Safety check'),
            subtitle: subtitle(check.label, check.refusal),
            value: check.on,
            onChanged: (_) => leaving(onSafetyCheck)(),
          ),
          if (screen.rulesLabel case final rules?)
            ListTile(
              key: const Key('agent-settings-rules'),
              leading: const Icon(Icons.verified_outlined),
              title: const Text('Rules'),
              subtitle: Text(rules),
              trailing: const Icon(Icons.chevron_right),
              onTap: leaving(_showRules),
            ),
        ],
      ),
    );
  }
}
