import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Lists every mode with what it lets the agent do; the mode picked, after one
/// more question where Rust asks for it. Null for none.
Future<PermissionModeView?> pickMode(
  BuildContext context,
  AgentSettingsView agent,
) async {
  final picked = await showDialog<ModeOption>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Permission mode'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (agent.modeRefusal case final refusal?) _Refusal(text: refusal),
            for (final option in agent.modes)
              _Choice(
                label: option.label,
                detail: option.detail,
                current: option.current,
                pending: option.pending,
                warn: option.unasked,
                onTap: () => Navigator.of(context).pop(option),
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
  if (picked == null || !context.mounted) return null;
  if (picked.needsConfirmation && !await _confirm(context, picked)) return null;
  return picked.mode;
}

/// Says what the safety check does, and offers to turn it on or off: what the
/// dialog's button asks for (`turnOn`), as turning it on lets Skywave approve
/// calls unasked. Null for neither.
Future<bool?> pickSafetyCheck(
  BuildContext context,
  SafetyCheckView check,
) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Safety check'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (check.refusal case final refusal?) _Refusal(text: refusal),
            Text(
              check.label,
              style: Theme.of(context).textTheme.bodySmall
                  ?.copyWith(color: SkyColors.of(context).muted),
            ),
            const SizedBox(height: 8),
            const Text(
              "Skywave approves a shell command itself when it can prove the command only reads files inside this session's folder. Anything else still asks you.",
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Close'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: Text(check.turnOn ? 'Turn on' : 'Turn off'),
        ),
      ],
    ),
  );
  return confirmed == true ? check.turnOn : null;
}

/// Asks once more before a mode that lets every tool run unasked.
Future<bool> _confirm(BuildContext context, ModeOption option) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) {
      final scheme = Theme.of(context).colorScheme;
      return AlertDialog(
        icon: Icon(Icons.warning_amber_rounded, color: scheme.error),
        title: Text('Switch to ${option.label}?'),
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
            child: Text('Switch to ${option.label}'),
          ),
        ],
      );
    },
  );
  return confirmed ?? false;
}

/// Lists the effort levels the running model takes; the one picked, or null.
/// A model that takes none says so.
Future<EffortView?> pickEffort(BuildContext context, AgentSettingsView agent) {
  return showDialog<EffortView>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Effort'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (agent.effortRefusal case final refusal?)
              _Refusal(text: refusal),
            if (agent.efforts.isEmpty)
              const Padding(
                padding: EdgeInsets.fromLTRB(24, 0, 24, 16),
                child: Text('This model takes no effort level.'),
              ),
            for (final option in agent.efforts)
              _Choice(
                label: option.label,
                detail: null,
                current: option.current,
                pending: option.pending,
                onTap: () => Navigator.of(context).pop(option.effort),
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

/// Lists the models the agents offer, and takes a model's name typed in: the
/// only way while none is offered. The id picked or the name typed, or null.
Future<String?> pickModel(BuildContext context, AgentSettingsView agent) {
  return showDialog<String>(
    context: context,
    builder: (context) => _ModelDialog(agent: agent),
  );
}

class _ModelDialog extends StatefulWidget {
  const _ModelDialog({required this.agent});

  final AgentSettingsView agent;

  @override
  State<_ModelDialog> createState() => _ModelDialogState();
}

class _ModelDialogState extends State<_ModelDialog> {
  final _name = TextEditingController();

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _submit() {
    final name = _name.text.trim();
    if (name.isNotEmpty) Navigator.of(context).pop(name);
  }

  @override
  Widget build(BuildContext context) {
    final agent = widget.agent;
    return AlertDialog(
      title: const Text('Model'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (agent.modelRefusal case final refusal?) _Refusal(text: refusal),
            for (final option in agent.models)
              _Choice(
                label: option.label,
                detail: option.detail,
                current: option.current,
                pending: option.pending,
                onTap: () => Navigator.of(context).pop(option.id),
              ),
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 8, 24, 0),
              child: TextField(
                controller: _name,
                autofocus: agent.models.isEmpty,
                decoration: InputDecoration(
                  labelText: 'Model name',
                  hintText: agent.modelName,
                  helperText: agent.models.isEmpty
                      ? 'The agent lists its models once it has started.'
                      : null,
                  helperMaxLines: 2,
                ),
                onSubmitted: (_) => _submit(),
              ),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Close'),
        ),
        ListenableBuilder(
          listenable: _name,
          builder: (context, _) => FilledButton(
            onPressed: _name.text.trim().isEmpty ? null : _submit,
            child: const Text('Switch'),
          ),
        ),
      ],
    );
  }
}

/// One mode or model in a picker: the current one checked, the one a
/// switch waits on marked.
class _Choice extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.detail,
    required this.current,
    required this.pending,
    required this.onTap,
    this.warn = false,
  });

  final String label;
  final String? detail;
  final bool current;
  final bool pending;

  /// Lets every tool run unasked.
  final bool warn;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 24),
      selected: current,
      leading: Icon(
        current
            ? Icons.check_circle
            : pending
            ? Icons.hourglass_top
            : Icons.circle_outlined,
        color: pending ? colors.warning : null,
      ),
      title: Text(
        label,
        style: warn ? TextStyle(color: theme.colorScheme.error) : null,
      ),
      subtitle: detail == null ? null : Text(detail!),
      trailing: pending
          ? Text(
              'switching…',
              style: theme.textTheme.labelSmall?.copyWith(
                color: colors.warning,
              ),
            )
          : null,
      onTap: onTap,
    );
  }
}

/// The agent's refusal of the last switch, over a picker's choices.
class _Refusal extends StatelessWidget {
  const _Refusal({required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(Icons.error_outline, size: 18, color: scheme.error),
          const SizedBox(width: 8),
          Expanded(
            child: Text(text, style: TextStyle(color: scheme.error)),
          ),
        ],
      ),
    );
  }
}
