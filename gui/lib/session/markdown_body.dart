import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' as foundation;
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/session/block_view.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/copy_button.dart';
import 'package:url_launcher/url_launcher.dart';

/// An agent message's markdown blocks as the hub parsed them, in one
/// column: a list item's content indented under its marker, a quote's
/// behind a bar. Text takes [style]; a link opens only after a dialog
/// shows where it goes, and one that does not open is told to the page
/// through [links].
///
/// Selected text copies as markdown: blocks a line apart (list items) or a
/// blank line apart, a block selected from its start behind its marker
/// (`- `, `1. `, `- [ ] `), heading hashes or quote, and a code block
/// fenced. Inline styles copy as plain text.
class MarkdownBody extends StatelessWidget {
  const MarkdownBody({
    required this.blocks,
    required this.style,
    required this.links,
    this.keys = const {},
    super.key,
  });

  final List<MarkdownBlock> blocks;
  final TextStyle style;
  final LinkFailures links;

  /// Keys for blocks by index, so a reader can scroll to a heading.
  final Map<int, Key> keys;

  /// Width of a list marker's column, and so of one level of indent.
  static const _indent = 22.0;

  @override
  Widget build(BuildContext context) {
    return _JoinedSelection(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (i, block) in blocks.indexed)
            Padding(
              key: keys[i],
              padding: EdgeInsets.only(
                top: i == 0 ? 0 : _gap(blocks[i - 1], block),
              ),
              child: _BlockSelection(
                lead: i == 0 ? '' : _lead(blocks[i - 1], block),
                prefix: _prefix(block),
                suffix: block.kind is MarkdownKindCode ? '\n```' : '',
                child: _framed(context, block, _content(context, block)),
              ),
            ),
        ],
      ),
    );
  }

  /// Items of one list sit closer than paragraphs do.
  static double _gap(MarkdownBlock above, MarkdownBlock block) =>
      _inList(above, block) ? 3 : 8;

  static bool _inList(MarkdownBlock above, MarkdownBlock block) =>
      block.marker != null && above.depth > 0;

  /// What a copy puts between [above] and [block]: a line break in a list,
  /// else a blank line.
  static String _lead(MarkdownBlock above, MarkdownBlock block) =>
      _inList(above, block) ? '\n' : '\n\n';

  /// The markdown a copy puts before [block]'s text: its quote, its indent
  /// (four spaces a level, which nests under any marker), its list marker
  /// as typed, its heading hashes or its code fence.
  static String _prefix(MarkdownBlock block) {
    final marker = switch (block.marker) {
      null => '',
      '•' => '- ',
      '☐' => '- [ ] ',
      '☑' => '- [x] ',
      final numbered => '$numbered ',
    };
    final nesting = block.depth - (block.marker == null ? 0 : 1);
    final kind = switch (block.kind) {
      MarkdownKindHeading(:final level) => '${'#' * level} ',
      MarkdownKindCode(:final lang) => '```${lang ?? ''}\n',
      _ => '',
    };
    return '${'> ' * block.quote}${'    ' * nesting}$marker$kind';
  }

  /// [child] behind its quote bar and under its list marker.
  Widget _framed(BuildContext context, MarkdownBlock block, Widget child) {
    final colors = SkyColors.of(context);
    var framed = child;
    final depth = block.depth;
    if (block.marker case final marker?) {
      framed = Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // A copy writes the marker as markdown ([_prefix]), not as drawn.
          SelectionContainer.disabled(
            child: SizedBox(
              width: _indent,
              child: Text(marker, style: style.copyWith(color: colors.muted)),
            ),
          ),
          Expanded(child: framed),
        ],
      );
    }
    final indent = (depth - (block.marker == null ? 0 : 1)) * _indent;
    if (indent > 0) {
      framed = Padding(
        padding: EdgeInsets.only(left: indent),
        child: framed,
      );
    }
    if (block.quote > 0) {
      framed = Container(
        padding: EdgeInsets.only(left: 10.0 * block.quote),
        decoration: BoxDecoration(
          border: Border(
            left: BorderSide(
              color: Theme.of(context).colorScheme.outlineVariant,
              width: 3,
            ),
          ),
        ),
        child: framed,
      );
    }
    return framed;
  }

  Widget _content(BuildContext context, MarkdownBlock block) {
    final theme = Theme.of(context);
    final muted = block.quote > 0
        ? style.copyWith(color: SkyColors.of(context).muted)
        : style;
    return switch (block.kind) {
      MarkdownKindParagraph(:final spans) => MarkdownSpans(
        spans: spans,
        style: muted,
        links: links,
      ),
      MarkdownKindHeading(:final level, :final spans) => MarkdownSpans(
        spans: spans,
        links: links,
        style: muted.copyWith(
          fontSize: switch (level) {
            1 => theme.textTheme.titleLarge?.fontSize,
            2 => theme.textTheme.titleMedium?.fontSize,
            _ => muted.fontSize,
          },
          fontWeight: FontWeight.bold,
        ),
      ),
      MarkdownKindCode(:final lang, :final text) => _CodeBlock(
        lang: lang,
        text: text,
        style: style,
      ),
      MarkdownKindRule() => Divider(
        height: 9,
        color: theme.colorScheme.outlineVariant,
      ),
      MarkdownKindTable(:final align, :final head, :final rows) => _MdTable(
        align: align,
        head: head,
        rows: rows,
        style: muted,
        links: links,
      ),
      _ => const SizedBox.shrink(),
    };
  }
}

/// A block's copied text and what goes between it and the block before.
class _BlockContent extends SelectedContent {
  const _BlockContent({required super.plainText, required this.lead});

  final String lead;
}

/// The selection over a whole [MarkdownBody]: its blocks' copies joined,
/// each after its [_BlockContent.lead] but the first. A selection area
/// joins its children's text with nothing, which runs the blocks together.
class _JoinedSelection extends StatefulWidget {
  const _JoinedSelection({required this.child});

  final Widget child;

  @override
  State<_JoinedSelection> createState() => _JoinedSelectionState();
}

class _JoinedSelectionState extends State<_JoinedSelection> {
  final _delegate = _JoinedSelectionDelegate();

  @override
  void dispose() {
    _delegate.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      SelectionContainer(delegate: _delegate, child: widget.child);
}

/// Static, as the region's own delegate is: it passes a drag's edges on to
/// a block the drag enters, which a bare multi-selectable delegate leaves
/// out, so a drag would stop at the block it started in.
class _JoinedSelectionDelegate extends StaticSelectionContainerDelegate {
  @override
  SelectedContent? getSelectedContent() {
    final copied = StringBuffer();
    var first = true;
    for (final selectable in selectables) {
      final content = selectable.getSelectedContent();
      if (content == null) {
        continue;
      }
      if (!first && content is _BlockContent) {
        copied.write(content.lead);
      }
      copied.write(content.plainText);
      first = false;
    }
    return first ? null : SelectedContent(plainText: copied.toString());
  }
}

/// One block as one selectable: copied with [prefix] when the selection
/// takes it from its start and [suffix] when to its end, so a few words
/// copy as just those words.
class _BlockSelection extends StatefulWidget {
  const _BlockSelection({
    required this.lead,
    required this.prefix,
    required this.suffix,
    required this.child,
  });

  final String lead;
  final String prefix;
  final String suffix;
  final Widget child;

  @override
  State<_BlockSelection> createState() => _BlockSelectionState();
}

class _BlockSelectionState extends State<_BlockSelection> {
  final _delegate = _BlockSelectionDelegate();

  @override
  void dispose() {
    _delegate.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _delegate
      ..lead = widget.lead
      ..prefix = widget.prefix
      ..suffix = widget.suffix;
    return SelectionContainer(delegate: _delegate, child: widget.child);
  }
}

/// Static for the same reason as [_JoinedSelectionDelegate]: a code block
/// or table holds more than one selectable.
class _BlockSelectionDelegate extends StaticSelectionContainerDelegate {
  String lead = '';
  String prefix = '';
  String suffix = '';

  @override
  SelectedContent? getSelectedContent() {
    final range = getSelection();
    final copied = super.getSelectedContent()?.plainText;
    if (range == null || copied == null) {
      return null;
    }
    final from = math.min(range.startOffset, range.endOffset);
    final to = math.max(range.startOffset, range.endOffset);
    return _BlockContent(
      plainText:
          '${from == 0 ? prefix : ''}$copied'
          '${to >= contentLength ? suffix : ''}',
      lead: lead,
    );
  }
}

/// The style of [span] in [scheme]: bold, italic and strike as it says,
/// mono for code, and the primary colour, underlined, for a link.
TextStyle markdownSpanStyle(ColorScheme scheme, MarkdownSpan span) {
  var style = TextStyle(
    fontWeight: span.bold ? FontWeight.bold : null,
    fontStyle: span.italic ? FontStyle.italic : null,
    decoration: span.strike ? TextDecoration.lineThrough : null,
  );
  if (span.code) {
    style = style.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
    );
  }
  if (span.link == null) return style;
  return style.copyWith(
    color: scheme.primary,
    decoration: TextDecoration.underline,
  );
}

/// Spans styled as [markdownSpanStyle] does, their links tappable, as
/// [openLink] opens them. Stateful only to own the tap recognisers.
class MarkdownSpans extends StatefulWidget {
  const MarkdownSpans({
    required this.spans,
    required this.style,
    required this.links,
    super.key,
  });

  final List<MarkdownSpan> spans;
  final TextStyle style;
  final LinkFailures links;

  @override
  State<MarkdownSpans> createState() => _MarkdownSpansState();
}

class _MarkdownSpansState extends State<MarkdownSpans> {
  final _taps = <TapGestureRecognizer>[];

  void _drop() {
    for (final tap in _taps) {
      tap.dispose();
    }
    _taps.clear();
  }

  @override
  void dispose() {
    _drop();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _drop();
    final code = <TextRange>[];
    var at = 0;
    for (final span in widget.spans) {
      final end = at + span.text.length;
      if (span.code) code.add(TextRange(start: at, end: end));
      at = end;
    }
    return CodeBackdrop(
      ranges: code,
      color: Theme.of(context).colorScheme.surfaceContainerHighest,
      child: Text.rich(
        TextSpan(
          style: widget.style,
          children: [for (final span in widget.spans) _span(context, span)],
        ),
      ),
    );
  }

  TextSpan _span(BuildContext context, MarkdownSpan span) {
    final style = markdownSpanStyle(Theme.of(context).colorScheme, span);
    final link = span.link;
    if (link == null) return TextSpan(text: span.text, style: style);
    final tap = TapGestureRecognizer()
      ..onTap = () => unawaited(openLink(context, link, widget.links));
    _taps.add(tap);
    return TextSpan(
      text: span.text,
      style: style,
      recognizer: tap,
      mouseCursor: SystemMouseCursors.click,
    );
  }
}

/// Paints the background of inline code under its paragraph. A
/// `TextStyle.backgroundColor` is painted with the text, over the
/// selection highlight `RenderParagraph` paints first, so selected code
/// would show no highlight.
class CodeBackdrop extends SingleChildRenderObjectWidget {
  const CodeBackdrop({
    required this.ranges,
    required this.color,
    required super.child,
    super.key,
  });

  /// The code spans, as offsets into the paragraph's text.
  final List<TextRange> ranges;
  final Color color;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderCodeBackdrop(ranges, color);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) {
    (renderObject as _RenderCodeBackdrop)
      ..ranges = ranges
      ..color = color;
  }
}

class _RenderCodeBackdrop extends RenderProxyBox {
  _RenderCodeBackdrop(this._ranges, this._color);

  List<TextRange> _ranges;
  set ranges(List<TextRange> value) {
    if (foundation.listEquals(_ranges, value)) return;
    _ranges = value;
    markNeedsPaint();
  }

  Color _color;
  set color(Color value) {
    if (_color == value) return;
    _color = value;
    markNeedsPaint();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    // Text in a selection area sits under a MouseRegion (and maybe
    // Semantics); proxies keep their child's offset.
    var node = child;
    while (node is RenderProxyBox) {
      node = node.child;
    }
    if (node is RenderParagraph && _ranges.isNotEmpty) {
      final paint = Paint()..color = _color;
      for (final range in _ranges) {
        final selection = TextSelection(
          baseOffset: range.start,
          extentOffset: range.end,
        );
        for (final box in node.getBoxesForSelection(selection)) {
          context.canvas.drawRect(box.toRect().shift(offset), paint);
        }
      }
    }
    super.paint(context, offset);
  }
}

/// Where a link in a message that did not open is told and answered, so
/// the page words the failure: [report] sends the page the system's reason
/// (null when the system only says no app opens the link), and [failure]
/// is the page's failure until the user's next intent there, which the
/// link's dialog shows.
class LinkFailures {
  const LinkFailures({required this.report, required this.failure});

  final void Function(String? reason) report;
  final foundation.ValueListenable<String?> failure;
}

/// Asks before opening [url] outside the app, showing it whole: a
/// message's link text may say anything. A link that does not open is told
/// to the page through [links]; the dialog stays and shows the page's
/// answer beside its Copy button, so the link can still be copied.
Future<void> openLink(BuildContext context, String url, LinkFailures links) =>
    showDialog<void>(
      context: context,
      builder: (context) => _OpenLinkDialog(url: url, links: links),
    );

class _OpenLinkDialog extends StatefulWidget {
  const _OpenLinkDialog({required this.url, required this.links});

  final String url;
  final LinkFailures links;

  @override
  State<_OpenLinkDialog> createState() => _OpenLinkDialogState();
}

class _OpenLinkDialogState extends State<_OpenLinkDialog> {
  /// This dialog told the page of an Open that failed, so the page's
  /// failure is the answer to it: shown until the page clears it.
  bool _reported = false;

  Future<void> _open() async {
    String? reason;
    try {
      final uri = Uri.parse(widget.url);
      if (await launchUrl(uri, mode: LaunchMode.externalApplication)) {
        if (mounted) Navigator.pop(context);
        return;
      }
    } on FormatException catch (error) {
      reason = error.message;
    } on Exception catch (error) {
      reason = '$error';
    }
    if (!mounted) return;
    setState(() => _reported = true);
    widget.links.report(reason);
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Open link?'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SelectableText(widget.url),
          ValueListenableBuilder(
            valueListenable: widget.links.failure,
            builder: (context, failure, _) => switch (failure) {
              final failure? when _reported => Padding(
                padding: const EdgeInsets.only(top: 12),
                child: Text(
                  failure,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ),
              _ => const SizedBox.shrink(),
            },
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () {
            unawaited(Clipboard.setData(ClipboardData(text: widget.url)));
            Navigator.pop(context);
          },
          child: const Text('Copy'),
        ),
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => unawaited(_open()),
          child: const Text('Open'),
        ),
      ],
    );
  }
}

/// A fenced or indented code block: monospace, scrolling sideways, with
/// its language and a copy button above.
class _CodeBlock extends StatelessWidget {
  const _CodeBlock({
    required this.lang,
    required this.text,
    required this.style,
  });

  final String? lang;
  final String text;
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final mono = theme.textTheme.bodySmall!.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
      height: 1.35,
      color: style.color,
    );
    return Container(
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainerHighest.withValues(alpha: 0.6),
        borderRadius: BorderRadius.circular(8),
      ),
      padding: const EdgeInsets.fromLTRB(10, 2, 2, 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              // A copy names the language in the fence instead.
              Expanded(
                child: SelectionContainer.disabled(
                  child: Text(
                    lang ?? '',
                    style: theme.textTheme.labelSmall?.copyWith(
                      color: colors.muted,
                    ),
                  ),
                ),
              ),
              IconButton(
                tooltip: 'Open code',
                visualDensity: VisualDensity.compact,
                iconSize: 16,
                icon: const Icon(Icons.open_in_full),
                onPressed: () => unawaited(
                  showCode(context, lang: lang, text: text, style: style),
                ),
              ),
              CopyButton(
                text: text,
                tooltip: 'Copy code',
                copied: 'Code copied',
                visualDensity: VisualDensity.compact,
                iconSize: 16,
              ),
            ],
          ),
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            primary: false,
            padding: const EdgeInsets.only(right: 8),
            child: Text(text, style: mono, softWrap: false),
          ),
        ],
      ),
    );
  }
}

/// A table fitted to the width it has: long columns wrap; it scrolls
/// sideways, with its scrollbar showing, only when its columns cannot fit
/// at their minimum width.
class _MdTable extends StatefulWidget {
  const _MdTable({
    required this.align,
    required this.head,
    required this.rows,
    required this.style,
    required this.links,
  });

  final List<MarkdownAlign> align;
  final List<MarkdownCell> head;
  final List<MarkdownRow> rows;
  final TextStyle style;
  final LinkFailures links;

  @override
  State<_MdTable> createState() => _MdTableState();
}

class _MdTableState extends State<_MdTable> {
  /// The narrowest a column goes, cell padding included, before the table
  /// scrolls sideways instead.
  static const _minColumn = 56.0;

  /// The widest a column may be in a table that scrolls sideways.
  static const _scrollColumn = 160.0;

  final _scroll = ScrollController();

  /// What [_minimumWidth] last measured, and from what.
  ({
    List<MarkdownCell> head,
    List<MarkdownRow> rows,
    TextStyle style,
    TextStyle base,
    TextScaler scaler,
    double width,
  })?
  _measured;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  /// The narrowest the table can shrink to: each column's longest word, or
  /// [_minColumn] if that is narrower, plus its cell padding. Measured with
  /// the text the cells draw; cached until the cells, the text style or the
  /// text scale change.
  double _minimumWidth(BuildContext context) {
    final base = DefaultTextStyle.of(context).style;
    final scaler = MediaQuery.textScalerOf(context);
    final cached = _measured;
    if (cached != null &&
        identical(cached.head, widget.head) &&
        identical(cached.rows, widget.rows) &&
        identical(cached.style, widget.style) &&
        cached.base == base &&
        cached.scaler == scaler) {
      return cached.width;
    }
    final scheme = Theme.of(context).colorScheme;
    final columns = widget.align.length;
    final headStyle = widget.style.copyWith(fontWeight: FontWeight.bold);
    final longest = List.filled(columns, 0.0);
    void measure(List<MarkdownCell> cells, TextStyle cellStyle) {
      for (var i = 0; i < columns && i < cells.length; i++) {
        final painter = TextPainter(
          text: TextSpan(
            style: base.merge(cellStyle),
            children: [
              for (final span in cells[i].spans)
                TextSpan(
                  text: span.text,
                  style: markdownSpanStyle(scheme, span),
                ),
            ],
          ),
          textDirection: TextDirection.ltr,
          textScaler: scaler,
        )..layout();
        longest[i] = math.max(longest[i], painter.minIntrinsicWidth);
        painter.dispose();
      }
    }

    measure(widget.head, headStyle);
    for (final row in widget.rows) {
      measure(row.cells, widget.style);
    }
    var width = 0.0;
    for (final word in longest) {
      // Cell padding is 8 on each side.
      width += math.min(word, _minColumn - 16) + 16;
    }
    _measured = (
      head: widget.head,
      rows: widget.rows,
      style: widget.style,
      base: base,
      scaler: scaler,
      width: width,
    );
    return width;
  }

  @override
  Widget build(BuildContext context) {
    final border = Theme.of(context).colorScheme.outlineVariant;
    final columns = widget.align.length;
    TableRow row(List<MarkdownCell> cells, TextStyle style) => TableRow(
      children: [
        for (var i = 0; i < columns; i++)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
            child: Align(
              alignment: switch (widget.align[i]) {
                MarkdownAlign.center => Alignment.center,
                MarkdownAlign.right => Alignment.centerRight,
                MarkdownAlign.left => Alignment.centerLeft,
              },
              widthFactor: 1,
              child: MarkdownSpans(
                spans: i < cells.length ? cells[i].spans : const [],
                style: style,
                links: widget.links,
              ),
            ),
          ),
      ],
    );
    final table = Table(
      defaultColumnWidth: const _FitColumnWidth(),
      border: TableBorder.all(color: border),
      children: [
        row(widget.head, widget.style.copyWith(fontWeight: FontWeight.bold)),
        for (final r in widget.rows) row(r.cells, widget.style),
      ],
    );
    final minWidth = _minimumWidth(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Align(
          alignment: Alignment.centerRight,
          child: IconButton(
            tooltip: 'Open table',
            iconSize: 16,
            visualDensity: VisualDensity.compact,
            icon: const Icon(Icons.open_in_full),
            onPressed: () => unawaited(
              showTable(
                context,
                align: widget.align,
                head: widget.head,
                rows: widget.rows,
                style: widget.style,
                links: widget.links,
              ),
            ),
          ),
        ),
        LayoutBuilder(
          builder: (context, constraints) {
            // Loosened by the Align, so a short table keeps its own width
            // inside a column that stretches its children.
            if (minWidth <= constraints.maxWidth + 0.5) {
              return Align(alignment: Alignment.centerLeft, child: table);
            }
            return Scrollbar(
              controller: _scroll,
              thumbVisibility: true,
              child: SingleChildScrollView(
                controller: _scroll,
                scrollDirection: Axis.horizontal,
                primary: false,
                padding: const EdgeInsets.only(bottom: 10),
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: columns * _scrollColumn,
                  ),
                  child: table,
                ),
              ),
            );
          },
        ),
      ],
    );
  }
}

/// A column as wide as its widest cell until the table is too wide; then it
/// may shrink down to its longest word, or to 56 px
/// (`_MdTableState._minColumn`) if that is narrower, and its text wraps.
class _FitColumnWidth extends TableColumnWidth {
  const _FitColumnWidth();

  @override
  double minIntrinsicWidth(Iterable<RenderBox> cells, double containerWidth) {
    var result = 0.0;
    for (final cell in cells) {
      result = math.max(
        result,
        math.min(
          cell.getMinIntrinsicWidth(double.infinity),
          _MdTableState._minColumn,
        ),
      );
    }
    return result;
  }

  @override
  double maxIntrinsicWidth(Iterable<RenderBox> cells, double containerWidth) {
    var result = 0.0;
    for (final cell in cells) {
      result = math.max(result, cell.getMaxIntrinsicWidth(double.infinity));
    }
    return result;
  }
}
