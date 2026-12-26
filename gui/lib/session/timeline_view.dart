import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/row_tile.dart';
import 'package:skywave_gui/src/bindings/bindings.dart' hide listEquals;

/// How close to the newest end still counts as showing it.
const _endSlack = 32.0;

/// The widest the timeline's column grows on a desktop window.
const timelineMaxWidth = 920.0;

/// The open session's timeline: a lazily built list keyed by row key, so
/// rows that arrive, change or move keep their place and scroll offset.
///
/// The list is reversed: the newest row is its first item, at scroll
/// offset 0 on the bottom edge. A viewport that shrinks (the keyboard
/// opening) then keeps the newest rows in view, and a short timeline sits
/// above the composer rather than under the app bar. While the user reads
/// older rows, the scroll physics keeps the newest row in view where it
/// was when the rows below it change.
///
/// It follows the newest row until the user scrolls away from it, and
/// tells the session page whenever that changes (`Following`: the read
/// marks depend on it); a button brings it back. It scrolls to the current
/// search match (and its line), and [reveal]s rows on request.
///
/// With no rows it says how to start, once Rust has sent the session's
/// rows: until then [rows] is null, and it shows nothing.
class TimelineView extends StatefulWidget {
  const TimelineView({
    required this.sessionId,
    required this.rows,
    required this.search,
    required this.subagent,
    required this.sendSession,
    required this.onSubagent,
    required this.onCrop,
    required this.onRead,
    required this.links,
    this.note,
    this.highlight,
    super.key,
  });

  /// The session shown.
  final String sessionId;

  /// The rows, oldest first, as Rust last sent them; null before it has. A
  /// change comes as a new list: the same list is taken as unchanged.
  final List<TimelineRow>? rows;

  /// The search through the rows, while one is open.
  final TimelineSearchView? search;

  /// The `Agent` call of the subagent whose timeline this is; null for the
  /// session's own.
  final String? subagent;
  final ValueChanged<SessionIntent> sendSession;

  /// Opens the reader on the row of the key given.
  final ValueChanged<String> onRead;

  /// Where a link in a row that did not open is told.
  final LinkFailures links;

  /// The note of the user's last action on a row, under that row.
  final ({String key, String text})? note;

  /// Shows the steps of the subagent that a call started.
  final ValueChanged<String> onSubagent;

  /// Opens the crop page on an output.
  final void Function(BlobTargetView target) onCrop;

  /// The row of the call an ask waits on, once Show in chat revealed it:
  /// edged and tinted in the warning colour, still, until the page drops
  /// it.
  final String? highlight;

  @override
  State<TimelineView> createState() => TimelineViewState();
}

class TimelineViewState extends State<TimelineView> {
  final _scroll = ScrollController();
  final _lineKey = GlobalKey(debugLabel: 'current match line');

  /// Holds keyboard focus for n/N and the arrows while no field does.
  final focusNode = FocusNode(debugLabel: 'timeline');

  /// The rows that are built, by key.
  final _slots = <String, BuildContext>{};

  /// The height each row was last laid out at, by key: the scroll extent of
  /// the rows not built is estimated from them. Heights depend on the width
  /// the text wraps at, so the cache is cleared when that width changes.
  final _heights = _Heights();
  double? _heightsWidth;

  /// The rows as last taken, and where each key is in them (the first row
  /// with a repeated key wins); [_heights] is indexed to them. Rows that
  /// change in place, keys where they were, keep both indexes.
  List<TimelineRow> _rows = const [];
  Map<String, int> _indexByKey = const {};

  /// Where the query matches, by row key, of the search as last sent.
  Map<String, TimelineHit> _hits = const {};

  /// The widget each row in view was last built as, by key, with what it was
  /// built from. A row built again from the same gets the same widget, which
  /// Flutter skips: a change rebuilds only the rows it touched, not every row
  /// in view.
  final _built = <String, _Built>{};

  bool _following = true;

  /// A row (and maybe its current match line) to bring into view, kept
  /// until it is in view or the user scrolls.
  ({String key, bool line})? _reveal;

  /// The rows in view, newest first, and where each one's top edge sat on
  /// screen, its distance up from the bottom edge of the view, taken when the
  /// rows change while the user reads older ones, until they are laid out.
  /// The newest of them still in the list stays put; only if all of them left
  /// does the view keep its offset.
  List<({String key, double screen})>? _held;

  late final _physics = _HoldPhysics(shift: _heldShift);

  /// The search match last scrolled to.
  (String?, int?) _searchTarget = (null, null);

  /// Whether the newest row is in view.
  bool get following => _following;

  /// Where the row keyed [key] is, or -1.
  int _indexOf(String key) => _indexByKey[key] ?? -1;

  void _takeRows(List<TimelineRow> rows) {
    final sameKeys = _sameKeys(rows, _rows);
    _rows = rows;
    if (sameKeys) return;
    final index = <String, int>{};
    for (var i = 0; i < rows.length; i++) {
      index.putIfAbsent(rows[i].key, () => i);
    }
    _indexByKey = index;
    _heights.index(rows);
  }

  /// Whether [a] and [b] hold the same keys in the same places.
  static bool _sameKeys(List<TimelineRow> a, List<TimelineRow> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i].key != b[i].key) return false;
    }
    return true;
  }

  void _takeSearch(TimelineSearchView? search) {
    _hits = {
      for (final hit in search?.hits ?? const <TimelineHit>[]) hit.key: hit,
    };
  }

  @override
  void initState() {
    super.initState();
    _takeRows(widget.rows ?? const []);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _jumpToEnd();
      _sendFollowing(true);
    });
    // A search open already (a search page hit opened the session at it):
    // its match is brought into view once the rows are laid out.
    _searchChanged(widget.search);
  }

  @override
  void didUpdateWidget(TimelineView oldWidget) {
    super.didUpdateWidget(oldWidget);
    final rows = widget.rows ?? const <TimelineRow>[];
    final session = widget.sessionId != oldWidget.sessionId;
    if (session || !identical(widget.links, oldWidget.links)) _built.clear();
    // Each change is a new list (TimelineRows): no row is compared.
    if (session || !identical(rows, _rows)) _rowsChanged(rows, session);
    if (!identical(widget.search, oldWidget.search)) {
      _searchChanged(widget.search);
    }
  }

  @override
  void dispose() {
    _scroll.dispose();
    focusNode.dispose();
    super.dispose();
  }

  /// Takes [rows], which changed since the last build, or are of another
  /// [session]; it runs before the build that lays them out, so the rows in
  /// view are still where they were.
  void _rowsChanged(List<TimelineRow> rows, bool session) {
    if (session) {
      // Another session: start at its newest row.
      _reveal = null;
      _following = true;
      _sendFollowing(true);
    }
    if (!_following && _reveal == null && _held == null) {
      final held = [
        for (final key in _keysInView())
          if (_topOf(key) case final top?)
            (key: key, screen: top - _scroll.position.pixels),
      ];
      if (held.isNotEmpty) _held = held;
    }
    // What scrolled out of view is built afresh if it comes back.
    _built.removeWhere((key, _) => !_slots.containsKey(key));
    _takeRows(rows);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      // The hold moves the view with no scroll notification, so following is
      // read again from where the view landed.
      if (_held != null && _scroll.hasClients) {
        _setFollowing(_scroll.position.extentBefore <= _endSlack);
      }
      _held = null;
      if (_reveal != null) {
        _stepReveal(4);
      } else if (_following) {
        _jumpToEnd();
      }
    });
  }

  /// Where the top edge of the row keyed [key] sits on screen, measured from
  /// the newest end, as last laid out.
  double? _topOf(String key) {
    final slot = _slots[key]?.findRenderObject();
    if (slot is! _RenderSlotBox) return null;
    final height = slot.height;
    if (height == null) return null;
    // The list wraps each row (repaint boundary, semantics): the list's
    // own child is a few boxes up.
    RenderObject? box = slot;
    while (box != null) {
      final parentData = box.parentData;
      if (parentData is SliverMultiBoxAdaptorParentData) {
        final offset = parentData.layoutOffset;
        if (offset == null) return null;
        return offset + height;
      }
      box = box.parent;
    }
    return null;
  }

  /// How far to scroll from the [pixels] the physics is about to return, so
  /// the newest held row still in the list is back where it was on screen. It
  /// measures on screen, not in the list: a correction the list makes during
  /// layout moves every row in the list but none on screen. With every held
  /// row gone, the view keeps its offset. A following view takes no hold: it
  /// stays at the newest end.
  double _heldShift(double pixels) {
    final held = _held;
    if (_following || held == null) return 0;
    for (final row in held) {
      final top = _topOf(row.key);
      if (top == null) continue;
      return top - row.screen - pixels;
    }
    return 0;
  }

  /// Re-records where each held row sits on screen at [pixels], the position
  /// the view has just moved to. A scroll made before the list lays out (a
  /// search step, a reveal, a drag or fling tick) moves the view, and the hold
  /// would otherwise return the place it measured at the record and undo that
  /// move. Before the layout, [_topOf] still gives the last laid-out tops,
  /// which is where the rows are on screen now. A correction the physics makes
  /// during layout is a `correctPixels` and sends no notification, so the hold
  /// does not re-record its own correction. A row with no laid-out top keeps
  /// its entry.
  void _rebaseHeld(double pixels) {
    final held = _held;
    if (held == null) return;
    _held = [
      for (final row in held)
        if (_topOf(row.key) case final top?)
          (key: row.key, screen: top - pixels)
        else
          row,
    ];
  }

  (String?, int?) _targetOf(TimelineSearchView? search) =>
      (search?.currentKey, search?.currentLine);

  /// Takes [search], sent anew, and scrolls to its current match once that
  /// moved, after the build that lays the rows out.
  void _searchChanged(TimelineSearchView? search) {
    _takeSearch(search);
    final target = _targetOf(search);
    if (target == _searchTarget) return;
    _searchTarget = target;
    final (key, line) = target;
    if (key == null) return;
    _reveal = (key: key, line: line != null);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _stepReveal(10);
    });
  }

  void _setFollowing(bool following, {bool force = false}) {
    if (following == _following && !force) return;
    setState(() => _following = following);
    _sendFollowing(following);
  }

  void _sendFollowing(bool following) => widget.sendSession(
    SessionIntentFollowing(
      sessionId: widget.sessionId,
      subagent: widget.subagent,
      following: following,
    ),
  );

  bool _onScroll(ScrollNotification note) {
    if (note.depth != 0) return false;
    if (note is UserScrollNotification) _reveal = null;
    if (note is ScrollUpdateNotification) _rebaseHeld(note.metrics.pixels);
    if (note is ScrollUpdateNotification || note is ScrollEndNotification) {
      _setFollowing(note.metrics.extentBefore <= _endSlack);
    }
    return false;
  }

  /// Scrolls to the newest row, at offset 0.
  void _jumpToEnd() {
    if (!_scroll.hasClients || _scroll.position.pixels <= 0) return;
    _scroll.jumpTo(0);
  }

  /// Scrolls to the oldest row; a lazily built list learns its full
  /// extent as it goes, so this checks again after each frame it jumped.
  void _jumpToOldest([int tries = 6]) {
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    if (position.pixels >= position.maxScrollExtent) return;
    _scroll.jumpTo(position.maxScrollExtent);
    if (tries <= 0) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _jumpToOldest(tries - 1);
    });
  }

  /// Jumps to the newest row and follows it again.
  void jumpToNewest() {
    _reveal = null;
    _setFollowing(true);
    _jumpToEnd();
  }

  /// Scrolls a viewport's worth towards older ([older]) or newer rows.
  void page({required bool older}) {
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    final step = position.viewportDimension * 0.85 * (older ? 1 : -1);
    _scroll.animateTo(
      (position.pixels + step).clamp(0, position.maxScrollExtent),
      duration: const Duration(milliseconds: 180),
      curve: Curves.easeOut,
    );
  }

  /// Brings the row keyed [key] into view, and with [line] the current
  /// search match's line in it, once it is built.
  void reveal(String key, {bool line = false}) {
    _reveal = (key: key, line: line);
    _stepReveal(10);
  }

  void _stepReveal(int tries) {
    final target = _reveal;
    if (target == null || !_scroll.hasClients) return;
    final lineContext = target.line ? _lineKey.currentContext : null;
    final rowContext = _slots[target.key];
    if (lineContext != null || rowContext != null) {
      // Alignment runs from the bottom edge in a reversed list: these put
      // the line 40% and the row 20% down from the top.
      Scrollable.ensureVisible(
        lineContext ?? rowContext!,
        alignment: lineContext != null ? 0.6 : 0.8,
        alignmentPolicy: ScrollPositionAlignmentPolicy.explicit,
      );
      // A match line may show only once the hub expanded its row: keep
      // the target for the next rows until it does.
      if (!target.line || lineContext != null) _reveal = null;
      return;
    }
    final index = _indexOf(target.key);
    if (index < 0 || tries <= 0) return;
    final guess = _estimate(index);
    if (guess == null) return;
    final position = _scroll.position;
    _scroll.jumpTo(guess.clamp(0, position.maxScrollExtent));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _stepReveal(tries - 1);
    });
  }

  /// Where the row at [index] probably starts, from the rows that are
  /// built: the nearest one's offset and their mean height. Offsets grow
  /// towards older rows.
  double? _estimate(int index) {
    var total = 0.0;
    var count = 0;
    ({int index, double offset})? nearest;
    for (final MapEntry(:key, value: context) in _slots.entries) {
      final box = context.findRenderObject();
      if (box is! RenderBox || !box.hasSize) continue;
      final at = _indexOf(key);
      if (at < 0) continue;
      total += box.size.height;
      count++;
      final offset = RenderAbstractViewport.of(box)
          .getOffsetToReveal(box, 0)
          .offset;
      if (nearest == null ||
          (at - index).abs() < (nearest.index - index).abs()) {
        nearest = (index: at, offset: offset);
      }
    }
    if (nearest == null || count == 0) return null;
    return nearest.offset + (nearest.index - index) * (total / count);
  }

  /// The keys of the rows in view that are in the timeline, newest first.
  List<String> _keysInView() {
    if (!_scroll.hasClients) return const [];
    final top = _scroll.position.pixels;
    final bottom = top + _scroll.position.viewportDimension;
    final inView = <({String key, int index})>[];
    for (final MapEntry(:key, value: context) in _slots.entries) {
      final box = context.findRenderObject();
      if (box is! RenderBox || !box.hasSize) continue;
      final start = RenderAbstractViewport.of(box)
          .getOffsetToReveal(box, 0)
          .offset;
      if (start >= bottom || start + box.size.height <= top) continue;
      final index = _indexOf(key);
      if (index >= 0) inView.add((key: key, index: index));
    }
    inView.sort((a, b) => b.index.compareTo(a.index));
    return [for (final item in inView) item.key];
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final shift = HardwareKeyboard.instance.isShiftPressed;
    final key = event.logicalKey;
    if (widget.search != null && key == LogicalKeyboardKey.keyN) {
      widget.sendSession(
        SessionIntentStepSearch(sessionId: widget.sessionId, older: !shift),
      );
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.home) {
      _reveal = null;
      _jumpToOldest();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.end) {
      jumpToNewest();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final rows = _rows;
    final search = widget.search;
    final currentKey = search?.currentKey;
    final note = widget.note;

    return Focus(
      focusNode: focusNode,
      onKeyEvent: _onKey,
      child: Listener(
        onPointerDown: (_) {
          if (!focusNode.hasFocus) focusNode.requestFocus();
        },
        child: Stack(
          children: [
            NotificationListener<ScrollNotification>(
              onNotification: _onScroll,
              child: LayoutBuilder(
                builder: (context, constraints) {
                  if (constraints.maxWidth != _heightsWidth) {
                    _heights.clear();
                    _heightsWidth = constraints.maxWidth;
                  }
                  final side = math.max(
                    0.0,
                    (constraints.maxWidth - timelineMaxWidth) / 2,
                  );
                  return Scrollbar(
                    controller: _scroll,
                    child: ListView.custom(
                      controller: _scroll,
                      physics: _physics,
                      reverse: true,
                      padding: EdgeInsets.fromLTRB(side, 8, side, 24),
                      childrenDelegate: _RowsDelegate(
                        rows: rows,
                        heights: _heights,
                        findChildIndexCallback: (key) {
                          final index = _indexOf(
                            (key as ValueKey<String>).value,
                          );
                          return index < 0 ? null : rows.length - 1 - index;
                        },
                        itemBuilder: (context, i) {
                          final row = rows[rows.length - 1 - i];
                          final current = row.key == currentKey;
                          final from = (
                            row: row,
                            note: note != null && note.key == row.key
                                ? note.text
                                : null,
                            hit: _hits[row.key],
                            current: current,
                            currentLine: current ? search?.currentLine : null,
                            highlight: row.key == widget.highlight,
                          );
                          if (_built[row.key] case final built?
                              when built.isFrom(from)) {
                            return built.slot;
                          }
                          // The callbacks read the widget when called, so a
                          // row kept from an earlier build calls the current
                          // ones.
                          final tile = RowTile(
                            sessionId: widget.sessionId,
                            row: row,
                            sendSession: (intent) => widget.sendSession(intent),
                            onSubagent: (call) => widget.onSubagent(call),
                            onCrop: (target) => widget.onCrop(target),
                            onRead: () => widget.onRead(row.key),
                            links: widget.links,
                            onRecreate: () => widget.sendSession(
                              SessionIntentStartRecreate(
                                sessionId: widget.sessionId,
                              ),
                            ),
                            note: from.note,
                            hit: from.hit,
                            current: current,
                            currentLine: from.currentLine,
                            currentLineKey: current ? _lineKey : null,
                          );
                          final slot = _Slot(
                            key: ValueKey(row.key),
                            rowKey: row.key,
                            slots: _slots,
                            heights: _heights,
                            child: from.highlight
                                ? _Highlight(child: tile)
                                : tile,
                          );
                          _built[row.key] = _Built(from, slot);
                          return slot;
                        },
                      ),
                    ),
                  );
                },
              ),
            ),
            if (widget.rows case final shown? when shown.isEmpty)
              Positioned.fill(
                child: Center(
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Text(
                      'Send a message to start the agent.',
                      textAlign: TextAlign.center,
                      style: Theme.of(context).textTheme.bodyMedium
                          ?.copyWith(color: SkyColors.of(context).muted),
                    ),
                  ),
                ),
              ),
            Positioned(
              right: 16,
              bottom: 16,
              child: AnimatedScale(
                scale: _following ? 0 : 1,
                duration: const Duration(milliseconds: 150),
                child: FloatingActionButton.small(
                  heroTag: null,
                  tooltip: 'Jump to newest',
                  onPressed: _following ? null : jumpToNewest,
                  child: const Icon(Icons.keyboard_double_arrow_down),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The platform's physics, plus a [shift] applied whenever a layout
/// changes the list's extent: the newest end is at offset 0, so rows that
/// arrive or grow there would otherwise push the rows in view up.
class _HoldPhysics extends ScrollPhysics {
  const _HoldPhysics({required this.shift, super.parent});

  final double Function(double pixels) shift;

  @override
  _HoldPhysics applyTo(ScrollPhysics? ancestor) =>
      _HoldPhysics(shift: shift, parent: buildParent(ancestor));

  @override
  double adjustPositionForNewDimensions({
    required ScrollMetrics oldPosition,
    required ScrollMetrics newPosition,
    required bool isScrolling,
    required double velocity,
  }) {
    final position = super.adjustPositionForNewDimensions(
      oldPosition: oldPosition,
      newPosition: newPosition,
      isScrolling: isScrolling,
      velocity: velocity,
    );
    final held = position + shift(position);
    if (held == position) return position;
    // The hold never scrolls past the ends: when the held place cannot be
    // reached, the view stops at the end. A position already past an end (an
    // overscroll in progress) is left to the physics.
    final min = newPosition.minScrollExtent;
    final max = newPosition.maxScrollExtent;
    if (position < min || position > max) return position;
    return math.min(math.max(held, min), max);
  }
}

/// The measured height of each row seen, by row key, with their running total
/// so the mean costs nothing per layout. For the current rows it also keeps
/// Fenwick trees (binary indexed trees) over their positions, so the sum of the
/// heights of the oldest rows costs O(log n) per layout.
class _Heights {
  final Map<String, double> _byKey = {};
  double _sum = 0;

  /// The position of each current row's key, oldest first.
  Map<String, int> _at = {};

  /// Fenwick trees over the positions, 1-based: the recorded height of each row
  /// (0 when none), and 1 for each row with a recorded height.
  Float64List _knownSum = Float64List(1);
  Int32List _knownCount = Int32List(1);

  bool get isEmpty => _byKey.isEmpty;

  double get mean => _sum / _byKey.length;

  /// Indexes the trees to [rows], oldest first. Called when the rows change.
  void index(List<TimelineRow> rows) {
    final n = rows.length;
    _at = {for (var i = 0; i < n; i++) rows[i].key: i};
    _knownSum = Float64List(n + 1);
    _knownCount = Int32List(n + 1);
    for (var i = 0; i < n; i++) {
      final height = _byKey[rows[i].key];
      if (height == null) continue;
      _knownSum[i + 1] = height;
      _knownCount[i + 1] = 1;
    }
    for (var i = 1; i <= n; i++) {
      final j = i + (i & -i);
      if (j <= n) {
        _knownSum[j] += _knownSum[i];
        _knownCount[j] += _knownCount[i];
      }
    }
  }

  void record(String key, double height) {
    final old = _byKey[key];
    _byKey[key] = height;
    _sum += height - (old ?? 0);
    final at = _at[key];
    if (at == null) return;
    _add(at, height - (old ?? 0), old == null ? 1 : 0);
  }

  void clear() {
    _byKey.clear();
    _sum = 0;
    _knownSum.fillRange(0, _knownSum.length, 0);
    _knownCount.fillRange(0, _knownCount.length, 0);
  }

  /// The sum of the recorded heights of the oldest [m] rows, and how many of
  /// them have one. [m] is clamped to the rows indexed.
  (double, int) oldest(int m) {
    var sum = 0.0;
    var count = 0;
    final n = _knownSum.length - 1;
    for (var i = math.min(math.max(m, 0), n); i > 0; i -= i & -i) {
      sum += _knownSum[i];
      count += _knownCount[i];
    }
    return (sum, count);
  }

  /// Adds to the trees at the 0-based position [at].
  void _add(int at, double height, int count) {
    for (var i = at + 1; i < _knownSum.length; i += i & -i) {
      _knownSum[i] += height;
      _knownCount[i] += count;
    }
  }
}

/// What a row in view was built from.
typedef _From = ({
  TimelineRow row,
  String? note,
  TimelineHit? hit,
  bool current,
  int? currentLine,
  bool highlight,
});

/// A row's widget and what it was built from.
class _Built {
  _Built(this.from, this.slot);

  final _From from;
  final Widget slot;

  /// Whether [other] would build the same widget: the same row, as Rust
  /// sent it (an unchanged row keeps its object, TimelineRows), and the same
  /// marks on it.
  bool isFrom(_From other) =>
      identical(from.row, other.row) &&
      from.note == other.note &&
      from.hit == other.hit &&
      from.current == other.current &&
      from.currentLine == other.currentLine &&
      from.highlight == other.highlight;
}

/// A row highlighted for an ask: a warning tint under it and an edge over
/// it, neither of which changes its height (the list keeps row heights).
class _Highlight extends StatelessWidget {
  const _Highlight({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final warning = SkyColors.of(context).warning;
    final radius = BorderRadius.circular(12);
    return DecoratedBox(
      key: const Key('timeline-highlight'),
      decoration: BoxDecoration(
        color: warning.withValues(alpha: 0.08),
        borderRadius: radius,
      ),
      child: DecoratedBox(
        position: DecorationPosition.foreground,
        decoration: BoxDecoration(
          border: Border.all(color: warning),
          borderRadius: radius,
        ),
        child: child,
      ),
    );
  }
}

/// The timeline's rows as the list's children. The default estimate of the
/// extent of the rows not built extrapolates from the rows built right now,
/// so the scrollbar's size changes with every scroll. This one sums the
/// heights the rows were last laid out at, from [heights], and uses their
/// mean only for a row never laid out.
class _RowsDelegate extends SliverChildBuilderDelegate {
  _RowsDelegate({
    required this.rows,
    required this.heights,
    required NullableIndexedWidgetBuilder itemBuilder,
    required int? Function(Key key) findChildIndexCallback,
  }) : super(
         itemBuilder,
         findChildIndexCallback: findChildIndexCallback,
         childCount: rows.length,
       );

  /// The timeline's rows, oldest first. The list is reversed: list index `i`
  /// shows `rows[rows.length - 1 - i]`.
  final List<TimelineRow> rows;

  /// The heights of the rows laid out so far, by key.
  final _Heights heights;

  @override
  double? estimateMaxScrollOffset(
    int firstIndex,
    int lastIndex,
    double leadingScrollOffset,
    double trailingScrollOffset,
  ) {
    final count = childCount;
    if (count == null) {
      return super.estimateMaxScrollOffset(
        firstIndex,
        lastIndex,
        leadingScrollOffset,
        trailingScrollOffset,
      );
    }
    if (lastIndex >= count - 1) return trailingScrollOffset;
    final mean = heights.isEmpty
        ? (trailingScrollOffset - leadingScrollOffset) /
              (lastIndex - firstIndex + 1)
        : heights.mean;
    final unbuilt = count - 1 - lastIndex;
    final (known, recorded) = heights.oldest(unbuilt);
    return trailingScrollOffset + known + (unbuilt - recorded) * mean;
  }
}

/// A built row, registered by key while it is in the tree so the timeline
/// can find where it is. A removed row leaves at once, when it is
/// deactivated: it is disposed only at the end of the frame, and asking
/// it for its render object during that frame's layout fails.
class _Slot extends StatefulWidget {
  const _Slot({
    required this.rowKey,
    required this.slots,
    required this.heights,
    required this.child,
    super.key,
  });

  final String rowKey;
  final Map<String, BuildContext> slots;
  final _Heights heights;
  final Widget child;

  @override
  State<_Slot> createState() => _SlotState();
}

class _SlotState extends State<_Slot> {
  @override
  void initState() {
    super.initState();
    widget.slots[widget.rowKey] = context;
  }

  @override
  void activate() {
    super.activate();
    widget.slots[widget.rowKey] = context;
  }

  @override
  void deactivate() {
    if (identical(widget.slots[widget.rowKey], context)) {
      widget.slots.remove(widget.rowKey);
    }
    super.deactivate();
  }

  @override
  Widget build(BuildContext context) => _SlotBox(
    rowKey: widget.rowKey,
    heights: widget.heights,
    child: widget.child,
  );
}

/// Sizes its child and keeps the height, so the hold can read a row's height
/// from the row itself, and the row's height goes to [heights] by its key.
class _SlotBox extends SingleChildRenderObjectWidget {
  const _SlotBox({required this.rowKey, required this.heights, super.child});

  final String rowKey;
  final _Heights heights;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderSlotBox(rowKey: rowKey, heights: heights);

  @override
  void updateRenderObject(BuildContext context, _RenderSlotBox renderObject) {
    renderObject
      ..rowKey = rowKey
      ..heights = heights;
  }
}

/// Keeps the row's height from its own layout: the hold needs it during the
/// viewport's layout, when a row's size may not be read.
class _RenderSlotBox extends RenderProxyBox {
  _RenderSlotBox({required this.rowKey, required this.heights});

  String rowKey;
  _Heights heights;
  double? height;

  @override
  void performLayout() {
    super.performLayout();
    height = size.height;
    heights.record(rowKey, size.height);
  }
}
