import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// An icon button that copies [text] to the clipboard. Once pressed it shows
/// a check and says [copied] as its tooltip, until it is given other text:
/// the acknowledgement stays where the user looked, and asks for nothing.
class CopyButton extends StatefulWidget {
  const CopyButton({
    required this.text,
    required this.tooltip,
    required this.copied,
    this.iconSize,
    this.visualDensity,
    super.key,
  });

  final String text;

  /// What the button does: `Copy code`.
  final String tooltip;

  /// What it did, once pressed: `Code copied`.
  final String copied;

  final double? iconSize;
  final VisualDensity? visualDensity;

  @override
  State<CopyButton> createState() => _CopyButtonState();
}

class _CopyButtonState extends State<CopyButton> {
  bool _copied = false;

  @override
  void didUpdateWidget(CopyButton oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text) _copied = false;
  }

  void _copy() {
    unawaited(Clipboard.setData(ClipboardData(text: widget.text)));
    setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: _copied ? widget.copied : widget.tooltip,
    iconSize: widget.iconSize,
    visualDensity: widget.visualDensity,
    icon: Icon(_copied ? Icons.check : Icons.copy),
    onPressed: _copy,
  );
}
