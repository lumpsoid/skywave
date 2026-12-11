import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Opens an agent message over the session at the window's full width, selectable, with an outline of its headings; back returns to the timeline where it was.
Future<void> showReader(
  BuildContext context, {
  required TimelineHolder timeline,
  required String rowKey,
  required SendIntent send,
}) => showDialog<void>(
  context: context,
  builder: (_) => Dialog.fullscreen(
    child: ReaderView(timeline: timeline, rowKey: rowKey, send: send),
  ),
);

/// Follows the row as the hub updates it: an expanded long message shows whole.
class ReaderView extends StatefulWidget {
  const ReaderView({
    required this.timeline,
    required this.rowKey,
    required this.send,
    super.key,
  });

  final TimelineHolder timeline;
  final String rowKey;
  final SendIntent send;

  @override
  State<ReaderView> createState() => _ReaderViewState();
}

class _ReaderViewState extends State<ReaderView> {
  final _scroll = ScrollController();
  final _keys = <int, GlobalKey>{};

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.timeline,
      builder: (context, _) {
        final index = widget.timeline.indexOf(widget.rowKey);
        return _page(context, index < 0 ? null : widget.timeline.rows[index]);
      },
    );
  }

  Widget _page(BuildContext context, TimelineRow? row) {
    // The whole message comes on its section once the hub expands it; until
    // then the row holds only the head of a long one.
    final whole = row?.sections
        .where((section) => section.markdown.isNotEmpty)
        .firstOrNull
        ?.markdown;
    final blocks = whole ?? row?.markdown ?? const <MarkdownBlock>[];
    final partial = row != null && whole == null && row.expandable;
    final headings = [
      for (final (index, block) in blocks.indexed)
        if (block.kind case MarkdownKindHeading(:final level, :final spans))
          (
            index: index,
            level: level,
            title: spans.map((span) => span.text).join(),
          ),
    ];
    return Scaffold(
      appBar: AppBar(
        leading: const CloseButton(),
        title: Text(row?.author ?? 'Message'),
        actions: [
          if (headings.isNotEmpty)
            PopupMenuButton<int>(
              tooltip: 'Outline',
              icon: const Icon(Icons.toc),
              itemBuilder: (_) => [
                for (final heading in headings)
                  PopupMenuItem(
                    value: heading.index,
                    child: Padding(
                      padding: EdgeInsets.only(
                        left: 12.0 * (heading.level - 1),
                      ),
                      child: Text(heading.title),
                    ),
                  ),
              ],
              onSelected: _jumpTo,
            ),
          IconButton(
            tooltip: 'Copy message',
            icon: const Icon(Icons.copy),
            onPressed: row == null
                ? null
                : () => widget.send(
                    GuiIntentCopy(key: widget.rowKey, what: CopyWhat.main),
                  ),
          ),
        ],
      ),
      body: row == null
          ? const Center(child: Text('This message is gone.'))
          : SelectionArea(
              child: Scrollbar(
                controller: _scroll,
                child: SingleChildScrollView(
                  controller: _scroll,
                  padding: const EdgeInsets.fromLTRB(20, 16, 20, 32),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      MarkdownBody(
                        blocks: blocks,
                        style: Theme.of(context).textTheme.bodyLarge!,
                        keys: {
                          for (final heading in headings)
                            heading.index: _keys.putIfAbsent(
                              heading.index,
                              GlobalKey.new,
                            ),
                        },
                      ),
                      if (partial)
                        Padding(
                          padding: const EdgeInsets.only(top: 16),
                          child: Wrap(
                            crossAxisAlignment: WrapCrossAlignment.center,
                            spacing: 8,
                            children: [
                              const Text(
                                'This is the start of a long message.',
                              ),
                              TextButton(
                                key: const Key('reader-read-all'),
                                onPressed: () => widget.send(
                                  GuiIntentExpandItem(key: widget.rowKey),
                                ),
                                child: const Text('Read it all'),
                              ),
                            ],
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
    );
  }

  /// Scrolls the heading at block [index] to the top of the reader.
  void _jumpTo(int index) {
    final target = _keys[index]?.currentContext;
    if (target != null) {
      unawaited(
        Scrollable.ensureVisible(
          target,
          duration: const Duration(milliseconds: 200),
        ),
      );
    }
  }
}
