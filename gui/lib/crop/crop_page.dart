import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/ui/kept.dart';

typedef CropChannel = PageChannel<CropShown, CropIntent>;

/// The crop page: which lines of an output every device keeps. The rules
/// are Rust's: the presets, the selection, whether Crop may be sent and what
/// to ask first. This page shows them, a virtualised list of the lines Rust
/// sends a window at a time (`ShowLines`), and a gutter that toggles lines
/// (`Toggle`): a tap toggles one, a shift-tap or long press the range from the
/// line tapped last. The `RouteStack` holds it while it is open.
class CropPage extends StatefulWidget {
  const CropPage({
    required this.channel,
    required this.link,
    required this.blobId,
    required this.title,
    required this.onBack,
    required this.onSent,
    super.key,
  });

  final CropChannel channel;
  final AppBarLink link;

  /// The output shown, the same for the page's life.
  final String blobId;

  /// What the page it was opened from calls the output.
  final String title;

  final VoidCallback onBack;

  /// The crop is queued: the page has done its work.
  final VoidCallback onSent;

  /// Lines asked for around the first one missing.
  static const window = 300;

  /// The height of one line.
  static const lineHeight = 22.0;

  @override
  State<CropPage> createState() => _CropPageState();
}

class _CropPageState extends State<CropPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: opened again during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<CropShown> _subscription;

  /// The last screen Rust sent; null before the answer to `Open`.
  CropScreen? _screen;

  /// Why the last thing the user asked for failed, shown until the next.
  String? _failure;

  /// The window last asked for, `(from, count)`, so a line missing from
  /// it asks only once. Null after each `Open`: Rust then knows of none.
  (int, int)? _asked;

  /// The line tapped last: where a shift-tap or long press extends from.
  int? _anchor;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void dispose() {
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(CropIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() {
    _asked = null;
    widget.channel.send(
      CropIntentOpen(
        epoch: widget.channel.epoch.value,
        visit: _visit,
        blobId: widget.blobId,
        title: widget.title,
      ),
    );
  }

  void _onShown(CropShown shown) {
    switch (shown) {
      case CropShownFailed(:final message):
        setState(() => _failure = message);
      // Another output's is for the page that took this one's place.
      case CropShownCrop(:final crop) when crop.blobId == widget.blobId:
        setState(() => _screen = crop);
      case CropShownSent(:final blobId) when blobId == widget.blobId:
        widget.onSent();
    }
  }

  void _send(CropIntent intent) {
    if (!mounted) return;
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  /// Asks for the window around line [index] once the frame is built.
  void _want(int index) {
    final asked = _asked;
    if (asked != null && index >= asked.$1 && index < asked.$1 + asked.$2) {
      return;
    }
    final from = math.max(0, index - CropPage.window ~/ 3);
    _asked = (from, CropPage.window);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      // Scrolling is no answer to a failure, which stays.
      widget.channel.send(
        CropIntentShowLines(from: from, count: CropPage.window),
      );
    });
  }

  void _tap(int index, {required bool extend}) {
    final anchor = _anchor;
    final first = extend && anchor != null ? anchor : index;
    _anchor = index;
    _send(CropIntentToggle(first: first, last: index));
  }

  Future<void> _crop(CropContentReady content, String question) async {
    final yes = await confirmIrreversible(
      context,
      question: question,
      action: 'Crop',
    );
    if (yes) _send(CropIntentCrop(keep: content.keep));
  }

  @override
  Widget build(BuildContext context) {
    final screen = _screen;
    final content = screen?.content;
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(
          title: const Text('Crop'),
          subtitle: Text(
            screen?.title ?? widget.title,
            style: muted,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
          link: widget.link,
        ),
        actions: [
          ApprovalsButton(link: widget.link),
          Padding(
            padding: const EdgeInsets.only(right: 12),
            child: FilledButton.icon(
              key: const Key('crop-send'),
              onPressed: switch (content) {
                final CropContentReady content =>
                  switch (content.confirmation) {
                    final question? => () => _crop(content, question),
                    null => null,
                  },
                _ => null,
              },
              icon: const Icon(Icons.content_cut),
              label: const Text('Crop'),
            ),
          ),
        ],
      ),
      body: ReadableWidth(
        maxWidth: 1100,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            if (screen != null)
              Expanded(
                child: switch (content) {
                  final CropContentReady content => _ready(
                    context,
                    screen,
                    content,
                    muted,
                  ),
                  final CropContentUnready content => _notReady(
                    screen,
                    content,
                    muted,
                  ),
                  _ => const SizedBox.shrink(),
                },
              ),
          ],
        ),
      ),
    );
  }

  /// The message, and for content not here its download.
  Widget _notReady(
    CropScreen screen,
    CropContentUnready content,
    TextStyle? muted,
  ) {
    final download = content.download;
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(content.message, textAlign: TextAlign.center),
            if (download != null)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(download.label, style: muted),
              ),
            if (download != null && download.canDownload)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: FilledButton.icon(
                  key: const Key('crop-download'),
                  onPressed: () => _send(const CropIntentDownload()),
                  icon: const Icon(Icons.download),
                  label: const Text('Download'),
                ),
              ),
            if (screen.pendingNote != null) _pending(screen),
          ],
        ),
      ),
    );
  }

  Widget _pending(CropScreen screen) => Padding(
    padding: const EdgeInsets.only(top: 8),
    child: Wrap(
      spacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Text(screen.pendingNote ?? ''),
        if (screen.discardId case final id?)
          TextButton(
            key: const Key('crop-discard'),
            onPressed: () => _send(CropIntentDiscard(commandId: id)),
            child: const Text('Discard'),
          ),
      ],
    ),
  );

  Widget _ready(
    BuildContext context,
    CropScreen screen,
    CropContentReady content,
    TextStyle? muted,
  ) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
          child: Text(
            content.keepsLabel,
            key: const Key('crop-keeps'),
            style: theme.textTheme.titleSmall,
          ),
        ),
        if (screen.pendingNote != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: _pending(screen),
          ),
        if (content.presets.isNotEmpty)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
            child: Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final (i, preset) in content.presets.indexed)
                  Kept(
                    inputs: (i, preset),
                    build: () => ActionChip(
                      key: Key('crop-preset-$i'),
                      label: Text(preset.label),
                      onPressed: () =>
                          _send(CropIntentSetKeep(keep: preset.keep)),
                    ),
                  ),
              ],
            ),
          ),
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 4),
          child: Text(
            'Tap a line to keep or drop it; shift-tap or long-press to '
            'keep or drop the lines from the one tapped last.',
            style: muted,
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: ListView.builder(
            key: const Key('crop-lines'),
            itemCount: content.lines,
            itemExtent: CropPage.lineHeight,
            itemBuilder: (_, i) => _line(content, i),
          ),
        ),
      ],
    );
  }

  /// Line [index] (0 the first), if the window holds it.
  static CropLine? _lineOf(CropWindow? window, int index) {
    if (window == null) return null;
    final at = index - window.from;
    return at >= 0 && at < window.lines.length ? window.lines[at] : null;
  }

  Widget _line(CropContentReady content, int i) {
    final line = _lineOf(content.window, i);
    if (line == null) _want(i);
    final number = '${i + 1}'.padLeft('${content.lines}'.length);
    final isAnchor = _anchor == i;
    return Kept(
      inputs: (i, line, number, isAnchor),
      build: () => _CropRow(
        key: Key('crop-line-$i'),
        line: line,
        number: number,
        isAnchor: isAnchor,
        onTap: ({required extend}) => _tap(i, extend: extend),
      ),
    );
  }
}

/// One line of the output: whether it is kept, its number and its text. A tap
/// toggles it; a shift-tap or long press extends from the line tapped last.
class _CropRow extends StatelessWidget {
  const _CropRow({
    required this.line,
    required this.number,
    required this.isAnchor,
    required this.onTap,
    super.key,
  });

  /// Null until the window that holds it is here.
  final CropLine? line;

  /// Padded to the width of the output's last.
  final String number;

  /// It is the line tapped last.
  final bool isAnchor;
  final void Function({required bool extend}) onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final kept = line?.kept ?? false;
    final mono = theme.textTheme.bodySmall?.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
    );
    return Material(
      color: kept
          ? theme.colorScheme.primaryContainer.withValues(alpha: 0.5)
          : Colors.transparent,
      child: InkWell(
        onTap: () => onTap(extend: HardwareKeyboard.instance.isShiftPressed),
        onLongPress: () => onTap(extend: true),
        child: Row(
          children: [
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8),
              child: Icon(
                kept ? Icons.check_box : Icons.check_box_outline_blank,
                size: 16,
                color: kept ? theme.colorScheme.primary : colors.muted,
              ),
            ),
            Text(
              number,
              style: mono?.copyWith(
                color: isAnchor ? theme.colorScheme.primary : colors.muted,
              ),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                line?.text ?? '',
                style: mono,
                maxLines: 1,
                softWrap: false,
                overflow: TextOverflow.clip,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
