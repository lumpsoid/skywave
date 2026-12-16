import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// A row per field: its label, muted, and its value whole and selectable
/// (a workdir is copied from here). Labels share a column, so the values
/// line up to skim; one too wide for it (a long model name) is never cut:
/// it takes its own line, its value beneath.
class FieldRows extends StatelessWidget {
  const FieldRows({
    required this.fields,
    this.horizontalPadding = 16,
    super.key,
  });

  /// The label column's width, at the text scale of 1.
  static const labelWidth = 112.0;

  final List<InfoFieldView> fields;
  final double horizontalPadding;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final label = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final value = theme.textTheme.bodyMedium;
    final scaler = MediaQuery.textScalerOf(context);
    final column = scaler.scale(labelWidth);
    bool fits(String text) {
      final painter = TextPainter(
        text: TextSpan(text: text, style: label),
        textDirection: Directionality.of(context),
        textScaler: scaler,
        maxLines: 1,
      )..layout();
      final width = painter.width;
      painter.dispose();
      return width <= column;
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final field in fields)
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: horizontalPadding,
              vertical: 4,
            ),
            child: fits(field.label)
                ? Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SizedBox(
                        width: column,
                        child: Text(field.label, style: label),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: SelectableText(field.value, style: value),
                      ),
                    ],
                  )
                : Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SelectableText(field.label, style: label),
                      Padding(
                        padding: EdgeInsets.only(left: column + 8),
                        child: SelectableText(field.value, style: value),
                      ),
                    ],
                  ),
          ),
      ],
    );
  }
}
