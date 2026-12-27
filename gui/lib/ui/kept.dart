import 'package:flutter/widgets.dart';

/// The widget [build] makes, made again only when [inputs] are no longer
/// equal to those it was made from; else the same widget, which Flutter
/// skips with all under it (docs/flutter-redraw.md). Around each part of a
/// page that a new screen from Rust mostly leaves as it was: a row, a bar,
/// the page's frame.
///
/// [build] reads nothing but [inputs], callbacks that read the page when
/// called, and listenables: no inherited widget, which would not rebuild it.
/// The widgets it makes may, each with its own context.
class Kept extends StatefulWidget {
  const Kept({required this.inputs, required this.build, super.key});

  /// Compared by `==`: a record of the values [build] reads, which the
  /// bindings' types compare field by field.
  final Object? inputs;
  final Widget Function() build;

  @override
  State<Kept> createState() => _KeptState();
}

class _KeptState extends State<Kept> {
  late Object? _inputs = widget.inputs;
  late Widget _child = widget.build();

  @override
  Widget build(BuildContext context) {
    if (widget.inputs != _inputs) {
      _inputs = widget.inputs;
      _child = widget.build();
    }
    return _child;
  }
}
