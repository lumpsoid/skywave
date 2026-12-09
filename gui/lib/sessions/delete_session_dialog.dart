import 'package:material_ui/material_ui.dart';

/// Where a session is deleted from.
enum DeleteScope { thisDevice, everywhere }

/// Asks where to delete [title] from, this device or everywhere, and says
/// what the user picked, or null when they kept it. Everywhere is offered
/// only when [everywhere] allows it: the server refuses a session whose
/// worktree is still on disk.
Future<DeleteScope?> confirmDeleteSession(
  BuildContext context, {
  required String title,
  required bool everywhere,
}) => showDialog<DeleteScope>(
  context: context,
  builder: (context) =>
      _DeleteSessionDialog(title: title, everywhere: everywhere),
);

class _DeleteSessionDialog extends StatefulWidget {
  const _DeleteSessionDialog({required this.title, required this.everywhere});

  final String title;
  final bool everywhere;

  @override
  State<_DeleteSessionDialog> createState() => _DeleteSessionDialogState();
}

class _DeleteSessionDialogState extends State<_DeleteSessionDialog> {
  DeleteScope _scope = DeleteScope.thisDevice;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return AlertDialog(
      title: const Text('Delete session?'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text('Delete ${widget.title} for good?'),
          const SizedBox(height: 8),
          RadioGroup<DeleteScope>(
            groupValue: _scope,
            onChanged: (scope) => setState(() => _scope = scope ?? _scope),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const RadioListTile(
                  key: Key('delete-this-device'),
                  value: DeleteScope.thisDevice,
                  contentPadding: EdgeInsets.zero,
                  title: Text('From this device'),
                  subtitle: Text('It stays on the server and other devices.'),
                ),
                RadioListTile(
                  key: const Key('delete-everywhere'),
                  value: DeleteScope.everywhere,
                  enabled: widget.everywhere,
                  contentPadding: EdgeInsets.zero,
                  title: const Text('Everywhere'),
                  subtitle: Text(
                    widget.everywhere
                        ? "On the server and every device. This can't be "
                              'undone.'
                        : 'Remove its worktree first: the server keeps a '
                              'session whose worktree is on disk.',
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Keep'),
        ),
        FilledButton(
          style: FilledButton.styleFrom(
            backgroundColor: colors.error,
            foregroundColor: colors.onError,
          ),
          onPressed: () => Navigator.of(context).pop(_scope),
          child: const Text('Delete'),
        ),
      ],
    );
  }
}
