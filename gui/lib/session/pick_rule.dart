import 'package:material_ui/material_ui.dart';

/// Asks which of [rules] to approve with always: the position of the one
/// picked, or `null` when dismissed.
Future<int?> pickRule(BuildContext context, List<String> rules) =>
    showDialog<int>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Always allow which rule?'),
        children: [
          for (final (at, rule) in rules.indexed)
            SimpleDialogOption(
              onPressed: () => Navigator.of(context).pop(at),
              child: Row(
                children: [
                  const Icon(Icons.rule, size: 18),
                  const SizedBox(width: 12),
                  Expanded(child: Text(rule)),
                ],
              ),
            ),
        ],
      ),
    );
