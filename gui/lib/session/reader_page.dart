import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/timeline_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

/// Opens an agent message over the session at the window's full width, selectable, with an outline of its headings; back returns to the timeline where it was.
Future<void> showReader(
  BuildContext context, {
  required ValueListenable<SessionShownPage?> shown,
  required TimelineRows timeline,
  required String rowKey,
  required ValueChanged<SessionIntent> sendSession,
  required LinkFailures links,
}) => showDialog<void>(
  context: context,
  builder: (_) => Dialog.fullscreen(
    child: ReaderView(
      shown: shown,
      timeline: timeline,
      rowKey: rowKey,
      sendSession: sendSession,
      links: links,
    ),
  ),
);

/// Follows the row as the session page sends it: an expanded long message
/// shows whole, the section Rust names. It covers the page, so it shows the
/// page's failure on top, until the user's next intent there.
class ReaderView extends StatefulWidget {
  const ReaderView({
    required this.shown,
    required this.timeline,
    required this.rowKey,
    required this.sendSession,
    required this.links,
    super.key,
  });

  /// The session page as Rust last sent it.
  final ValueListenable<SessionShownPage?> shown;

  /// The rows of the page's view, the message's among them.
  final TimelineRows timeline;
  final String rowKey;
  final ValueChanged<SessionIntent> sendSession;

  /// Where a link in the message that did not open is told; its `failure`
  /// is the page's, which the reader shows.
  final LinkFailures links;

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
      listenable: Listenable.merge([
        widget.shown,
        widget.timeline,
        widget.links.failure,
      ]),
      builder: (context, _) {
        final page = widget.shown.value;
        final row = widget.timeline.row(widget.rowKey);
        final note = switch (page?.rowEffect) {
          RowEffectView(:final key, kind: RowEffectKindCopy(:final note)) ||
          RowEffectView(
            :final key,
            kind: RowEffectKindNote(:final note),
          ) when key == widget.rowKey => note,
          _ => null,
        };
        return _page(context, page?.sessionId, row, note);
      },
    );
  }

  Widget _page(
    BuildContext context,
    String? sessionId,
    TimelineRow? row,
    String? note,
  ) {
    // The whole message comes on the section Rust names once it is expanded;
    // until then the row holds only the head of a long one.
    final section = row?.readerSection;
    final whole = row == null || section == null
        ? null
        : row.sections.elementAtOrNull(section)?.markdown;
    final blocks = whole ?? row?.markdown ?? const <MarkdownBlock>[];
    final partial = row != null && section == null && row.expandable;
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
        // What the last Copy came to, beside the button, until the next intent.
        bottom: note == null
            ? null
            : PreferredSize(
                preferredSize: const Size.fromHeight(24),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 6),
                  child: Align(
                    alignment: Alignment.centerRight,
                    child: Text(
                      note,
                      key: const Key('reader-note'),
                      style: Theme.of(context).textTheme.labelSmall,
                    ),
                  ),
                ),
              ),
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
            onPressed: row == null || sessionId == null
                ? null
                : () => widget.sendSession(
                    SessionIntentCopy(
                      sessionId: sessionId,
                      key: widget.rowKey,
                      what: CopyWhat.main,
                    ),
                  ),
          ),
        ],
      ),
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.links.failure.value case final failure?)
            FailureNote(message: failure),
          Expanded(
            child: row == null || sessionId == null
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
                              links: widget.links,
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
                                      onPressed: () => widget.sendSession(
                                        SessionIntentExpandItem(
                                          sessionId: sessionId,
                                          key: widget.rowKey,
                                        ),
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
          ),
        ],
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
