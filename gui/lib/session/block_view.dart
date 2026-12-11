/// One block of an agent message, or the whole message, over the session in a fullscreen dialog.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';

/// Shows [body] over the session, fullscreen, under [title] and [actions],
/// with a close button. The dialog is on the root navigator, so back closes
/// it and the timeline under it stays mounted.
Future<void> showFullscreen(
  BuildContext context, {
  required Widget title,
  List<Widget> actions = const [],
  required Widget body,
}) => showDialog<void>(
  context: context,
  builder: (_) => Dialog.fullscreen(
    child: Scaffold(
      appBar: AppBar(
        leading: const CloseButton(),
        title: title,
        actions: actions,
      ),
      body: body,
    ),
  ),
);

/// [child] at its natural [size], zoomed out at first so its width fits the
/// screen; a pinch or scroll zooms in, up to 4x.
class FitViewer extends StatefulWidget {
  const FitViewer({
    required this.size,
    required this.child,
    this.overlay,
    super.key,
  });

  /// The child's natural size.
  final Size size;
  final Widget child;

  /// Painted over the viewer, following its transform. It never takes
  /// pointer events.
  final Widget Function(BuildContext context, Matrix4 transform)? overlay;

  @override
  State<FitViewer> createState() => _FitViewerState();
}

class _FitViewerState extends State<FitViewer> {
  TransformationController? _transform;
  double? _width;

  @override
  void dispose() {
    _transform?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ClipRect(
      child: LayoutBuilder(
        builder: (context, constraints) {
          final fit = math.min(1.0, constraints.maxWidth / widget.size.width);
          if (_width != constraints.maxWidth) {
            _width = constraints.maxWidth;
            final old = _transform;
            _transform = TransformationController(
              Matrix4.diagonal3Values(fit, fit, 1),
            );
            // The old viewer still holds its controller until it unmounts.
            if (old != null) {
              WidgetsBinding.instance.addPostFrameCallback(
                (_) => old.dispose(),
              );
            }
          }
          return Stack(
            children: [
              InteractiveViewer(
                key: ValueKey(_width),
                transformationController: _transform,
                constrained: false,
                minScale: fit,
                maxScale: 4,
                boundaryMargin: EdgeInsets.zero,
                child: SizedBox.fromSize(
                  size: widget.size,
                  child: widget.child,
                ),
              ),
              if (widget.overlay case final overlay?)
                Positioned.fill(
                  child: IgnorePointer(
                    child: AnimatedBuilder(
                      animation: _transform!,
                      builder: (context, _) =>
                          overlay(context, _transform!.value),
                    ),
                  ),
                ),
            ],
          );
        },
      ),
    );
  }
}

/// Opens one code block alone, fullscreen, with its text in a
/// [FitViewer] and a copy button.
Future<void> showCode(
  BuildContext context, {
  String? lang,
  required String text,
  required TextStyle style,
}) {
  final mono = style.copyWith(
    fontFamily: monoFamily,
    fontFamilyFallback: monoFallback,
    height: 1.35,
  );
  final painter = TextPainter(
    text: TextSpan(text: text, style: mono),
    textDirection: TextDirection.ltr,
    textScaler: MediaQuery.textScalerOf(context),
  )..layout();
  final size = Size(painter.width + 32, painter.height + 32);
  painter.dispose();
  return showFullscreen(
    context,
    title: Text(lang ?? 'Code'),
    actions: [
      IconButton(
        tooltip: 'Copy code',
        icon: const Icon(Icons.copy),
        onPressed: () {
          unawaited(Clipboard.setData(ClipboardData(text: text)));
          ScaffoldMessenger.maybeOf(context)
              ?.showSnackBar(const SnackBar(content: Text('Code copied')));
        },
      ),
    ],
    body: FitViewer(
      size: size,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Text(text, style: mono, softWrap: false),
      ),
    ),
  );
}
