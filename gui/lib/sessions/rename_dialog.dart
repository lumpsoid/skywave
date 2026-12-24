import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/screen/readable_width.dart';

/// Asks for a session's name, starting from [initial], over the session list
/// or the open session. The page showing it takes it away on [onSubmit] and
/// [onCancel]. Blank restores the default title.
class RenameDialog extends StatefulWidget {
  const RenameDialog({
    required this.initial,
    required this.onSubmit,
    required this.onCancel,
    super.key,
  });

  final String initial;
  final void Function(String name) onSubmit;
  final VoidCallback onCancel;

  @override
  State<RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<RenameDialog> {
  late final _name = TextEditingController(text: widget.initial)
    ..selection = TextSelection(
      baseOffset: 0,
      extentOffset: widget.initial.length,
    );

  void _submit() => widget.onSubmit(_name.text);

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return StateDialog(
      label: 'Cancel rename',
      onDismiss: widget.onCancel,
      child: CallbackShortcuts(
        bindings: {
          const SingleActivator(LogicalKeyboardKey.escape): widget.onCancel,
        },
        child: AlertDialog(
          title: const Text('Rename session'),
          content: SizedBox(
            width: 420,
            child: TextField(
              key: const Key('rename-field'),
              controller: _name,
              autofocus: true,
              decoration: const InputDecoration(
                labelText: 'Name',
                helperText: 'Empty restores the default title.',
              ),
              onSubmitted: (_) => _submit(),
            ),
          ),
          actions: [
            TextButton(onPressed: widget.onCancel, child: const Text('Cancel')),
            FilledButton(onPressed: _submit, child: const Text('Rename')),
          ],
        ),
      ),
    );
  }
}
