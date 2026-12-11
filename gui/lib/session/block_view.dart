/// One block of an agent message, or the whole message, over the session in a fullscreen dialog.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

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
/// screen; a pinch, or ctrl and the wheel, zooms in, up to 4x; the wheel
/// scrolls.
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
  Size _viewport = Size.zero;

  /// What the viewer zooms: the child, padded to cover the viewport at the
  /// fit zoom.
  Size _scene = Size.zero;

  /// Whether a mouse is over the view. A mouse's wheel pans the view, so a
  /// mouse over it turns InteractiveViewer's zoom off, unless ctrl is held.
  bool _mouseOver = false;
  bool _ctrl = HardwareKeyboard.instance.isControlPressed;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _transform?.dispose();
    super.dispose();
  }

  /// Tracks ctrl, which decides whether the mouse zooms. Never consumes a key.
  bool _onKey(KeyEvent event) {
    final ctrl = HardwareKeyboard.instance.isControlPressed;
    if (ctrl != _ctrl) setState(() => _ctrl = ctrl);
    return false;
  }

  /// A mouse's wheel pans the view, unless ctrl is held, which zooms. A
  /// trackpad already pans in InteractiveViewer.
  void _signal(PointerSignalEvent event) {
    if (event is PointerScrollEvent &&
        event.kind != PointerDeviceKind.trackpad &&
        !_ctrl) {
      _pan(event.scrollDelta);
    }
  }

  /// Moves the view by [delta], keeping the child within the viewport's
  /// edges.
  void _pan(Offset delta) {
    final m = _transform!.value.clone();
    final s = m.getMaxScaleOnAxis();
    final t = m.getTranslation();
    final minX = math.min(0.0, _viewport.width - _scene.width * s);
    final minY = math.min(0.0, _viewport.height - _scene.height * s);
    m.setTranslationRaw(
      math.min(math.max(t.x - delta.dx, minX), 0.0),
      math.min(math.max(t.y - delta.dy, minY), 0.0),
      0,
    );
    _transform!.value = m;
  }

  @override
  Widget build(BuildContext context) {
    return ClipRect(
      child: LayoutBuilder(
        builder: (context, constraints) {
          _viewport = constraints.biggest;
          final fit = math.min(1.0, constraints.maxWidth / widget.size.width);
          // InteractiveViewer never scales the scene below what covers the
          // viewport both ways, so a block shorter than the screen would
          // jump to the largest zoom and never zoom back out. The scene is
          // at least the viewport at the fit zoom, the block at its top
          // left.
          _scene = Size(
            math.max(widget.size.width, _viewport.width / fit),
            math.max(widget.size.height, _viewport.height / fit),
          );
          if (_width != constraints.maxWidth) {
            _width = constraints.maxWidth;
            final old = _transform;
            // z scales too, as InteractiveViewer's own zoom does: it reads
            // the scale as the largest of the three, so z at 1 would read
            // as 1 however far the view is zoomed out.
            _transform = TransformationController(
              Matrix4.diagonal3Values(fit, fit, fit),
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
              MouseRegion(
                onEnter: (_) => setState(() => _mouseOver = true),
                onExit: (_) => setState(() => _mouseOver = false),
                child: Listener(
                  onPointerSignal: _signal,
                  child: InteractiveViewer(
                    key: ValueKey(_width),
                    transformationController: _transform,
                    // Touch has no hover, so a pinch always zooms.
                    scaleEnabled: !_mouseOver || _ctrl,
                    constrained: false,
                    minScale: fit,
                    maxScale: 4,
                    boundaryMargin: EdgeInsets.zero,
                    child: SizedBox.fromSize(
                      size: _scene,
                      child: Align(
                        alignment: Alignment.topLeft,
                        child: SizedBox.fromSize(
                          size: widget.size,
                          child: widget.child,
                        ),
                      ),
                    ),
                  ),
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
}) => showFullscreen(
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
  body: _CodeView(text: text, style: style),
);

/// A code block's text in a [FitViewer], sized by measuring it as drawn: with
/// the dialog's inherited style merged in, as [Text] merges it.
class _CodeView extends StatelessWidget {
  const _CodeView({required this.text, required this.style});

  final String text;
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    final mono = DefaultTextStyle.of(context).style.merge(
      style.copyWith(
        fontFamily: monoFamily,
        fontFamilyFallback: monoFallback,
        height: 1.35,
      ),
    );
    final painter = TextPainter(
      text: TextSpan(text: text, style: mono),
      textDirection: TextDirection.ltr,
      textScaler: MediaQuery.textScalerOf(context),
    )..layout();
    final size = Size(
      painter.width.ceilToDouble() + 32,
      painter.height.ceilToDouble() + 32,
    );
    painter.dispose();
    return FitViewer(
      size: size,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Text(text, style: mono, softWrap: false),
      ),
    );
  }
}

/// The table's text as tab-separated lines, head first. A cell's text is
/// its spans' text with tabs and line breaks turned to spaces; a row is cut
/// or padded with empty cells to the head's length.
String tableTsv(List<MarkdownCell> head, List<MarkdownRow> rows) {
  String line(List<MarkdownCell> cells) => [
    for (var c = 0; c < head.length; c++)
      if (c < cells.length) _tsvCell(cells[c]) else '',
  ].join('\t');
  return [line(head), for (final row in rows) line(row.cells)].join('\n');
}

String _tsvCell(MarkdownCell cell) => cell.spans
    .map((span) => span.text)
    .join()
    .replaceAll(RegExp(r'[\t\r\n]'), ' ');

/// Opens one table alone, fullscreen, fit to the screen's width, with its
/// header row and first column pinned as it scrolls, and a copy button.
Future<void> showTable(
  BuildContext context, {
  required List<MarkdownAlign> align,
  required List<MarkdownCell> head,
  required List<MarkdownRow> rows,
  required TextStyle style,
}) => showFullscreen(
  context,
  title: const Text('Table'),
  actions: [
    IconButton(
      tooltip: 'Copy table',
      icon: const Icon(Icons.copy),
      onPressed: () {
        unawaited(Clipboard.setData(ClipboardData(text: tableTsv(head, rows))));
        ScaffoldMessenger.maybeOf(context)
            ?.showSnackBar(const SnackBar(content: Text('Table copied')));
      },
    ),
  ],
  body: _TableView(align: align, head: head, rows: rows, style: style),
);

/// A table as a grid whose cells are measured once: each column as wide as
/// its text, within limits, and each row as tall as its tallest cell. The
/// header row and first column are drawn again as overlays, each moved on
/// the one axis that scrolls it out of view, so they stay in place.
class _TableView extends StatelessWidget {
  const _TableView({
    required this.align,
    required this.head,
    required this.rows,
    required this.style,
  });

  final List<MarkdownAlign> align;
  final List<MarkdownCell> head;
  final List<MarkdownRow> rows;
  final TextStyle style;

  /// A column's text is at least [_minText] and at most [_maxText] wide,
  /// before the cell padding (8 each side) is added.
  static const _minText = 24.0;
  static const _maxText = 320.0;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final scaler = MediaQuery.textScalerOf(context);
    final lines = [head, for (final row in rows) row.cells];
    final columns = align.length;
    // As the cells draw it: the inherited style merged in, as [Text] does.
    final base = DefaultTextStyle.of(context).style.merge(style);
    final headStyle = base.copyWith(fontWeight: FontWeight.bold);
    TextStyle rowStyle(int r) => r == 0 ? headStyle : base;
    List<MarkdownSpan> spans(int r, int c) =>
        c < lines[r].length ? lines[r][c].spans : const [];
    TextPainter painter(int r, int c) => TextPainter(
      text: TextSpan(
        style: rowStyle(r),
        children: [
          for (final span in spans(r, c))
            TextSpan(text: span.text, style: markdownSpanStyle(scheme, span)),
        ],
      ),
      textDirection: TextDirection.ltr,
      textScaler: scaler,
    );

    final natural = List.filled(columns, 0.0);
    for (var r = 0; r < lines.length; r++) {
      for (var c = 0; c < columns; c++) {
        final text = painter(r, c)..layout();
        natural[c] = math.max(natural[c], text.maxIntrinsicWidth);
        text.dispose();
      }
    }
    final colWidth = [
      for (final w in natural)
        math.min(math.max(w.ceilToDouble(), _minText), _maxText) + 16,
    ];
    final rowHeight = List.filled(lines.length, 0.0);
    for (var r = 0; r < lines.length; r++) {
      for (var c = 0; c < columns; c++) {
        final text = painter(r, c)..layout(maxWidth: colWidth[c] - 16);
        rowHeight[r] = math.max(rowHeight[r], text.height + 8);
        text.dispose();
      }
    }
    final gridWidth = colWidth.fold(0.0, (sum, w) => sum + w);
    final gridHeight = rowHeight.fold(0.0, (sum, h) => sum + h);

    // Row [r]'s cells, or only its first when [first]; [background], if
    // any, is painted behind each.
    List<Widget> cells(int r, {Color? background, bool first = false}) => [
      for (var c = 0; c < (first ? 1 : columns); c++)
        SizedBox(
          width: colWidth[c],
          height: rowHeight[r],
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: background,
              border: Border.all(color: scheme.outlineVariant, width: 0.5),
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
              child: Align(
                alignment: switch (align[c]) {
                  MarkdownAlign.center => Alignment.center,
                  MarkdownAlign.right => Alignment.centerRight,
                  MarkdownAlign.left => Alignment.centerLeft,
                },
                child: MarkdownSpans(spans: spans(r, c), style: rowStyle(r)),
              ),
            ),
          ),
        ),
    ];

    final grid = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (var r = 0; r < lines.length; r++)
          Row(mainAxisSize: MainAxisSize.min, children: cells(r)),
      ],
    );
    return FitViewer(
      size: Size(gridWidth, gridHeight),
      child: grid,
      overlay: (_, m) {
        final s = m.getMaxScaleOnAxis();
        final t = m.getTranslation();
        final paper = scheme.surface;
        return Stack(
          children: [
            if (t.y < 0)
              Positioned(
                left: 0,
                top: 0,
                right: 0,
                height: rowHeight[0] * s,
                child: _pinned(
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: cells(0, background: paper),
                  ),
                  Matrix4.translationValues(t.x, 0, 0) *
                      Matrix4.diagonal3Values(s, s, 1),
                ),
              ),
            if (t.x < 0)
              Positioned(
                left: 0,
                top: 0,
                bottom: 0,
                width: colWidth[0] * s,
                child: _pinned(
                  Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      for (var r = 0; r < lines.length; r++)
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: cells(r, background: paper, first: true),
                        ),
                    ],
                  ),
                  Matrix4.translationValues(0, t.y, 0) *
                      Matrix4.diagonal3Values(s, s, 1),
                ),
              ),
            if (t.x < 0 && t.y < 0)
              Positioned(
                left: 0,
                top: 0,
                width: colWidth[0] * s,
                height: rowHeight[0] * s,
                child: _pinned(
                  cells(0, background: paper, first: true).single,
                  Matrix4.diagonal3Values(s, s, 1),
                ),
              ),
          ],
        );
      },
    );
  }
}

/// [child] at its natural size under [transform], clipped to the strip it
/// is drawn in, which may be narrower or shorter than the child.
Widget _pinned(Widget child, Matrix4 transform) => ClipRect(
  child: OverflowBox(
    alignment: Alignment.topLeft,
    minWidth: 0,
    maxWidth: double.infinity,
    minHeight: 0,
    maxHeight: double.infinity,
    child: Transform(transform: transform, child: child),
  ),
);
