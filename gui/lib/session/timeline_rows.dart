import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// One view of a session's timeline as Rust's `TimelineShown` gives it
/// (D72): its rows, oldest first, and its search. A `Reset` of the view
/// replaces both; a `Patch` on the rev held changes them. Notifies on each
/// change.
///
/// A patch on another rev means one was lost: the rows then wait for a
/// `Reset`, taking no patch until it comes, and [onLost] asks for one (the
/// session page sends `Open` again while it is on top).
class TimelineRows extends ChangeNotifier {
  TimelineRows({
    required Stream<TimelineShown> shown,
    required this._sessionId,
    required this._subagent,
    required this.onLost,
  }) {
    _subscription = shown.listen(_take);
  }

  /// Asks Rust for the view's rows anew.
  final VoidCallback onLost;

  late final StreamSubscription<TimelineShown> _subscription;

  String _sessionId;

  /// The `Agent` call of the subagent whose view this is; null for the
  /// session's own.
  String? _subagent;

  List<TimelineRow>? _rows;
  TimelineSearchView? _search;

  /// The rev of what is held; null while waiting for a `Reset`.
  int? _rev;

  /// The rows, oldest first; null until Rust sent the view's. Each change is
  /// a new list, so `identical` tells whether they changed.
  List<TimelineRow>? get rows => _rows;

  /// The search through the rows, while one is open.
  TimelineSearchView? get search => _search;

  /// The row keyed [key], if the view has it.
  TimelineRow? row(String key) =>
      _rows?.where((row) => row.key == key).firstOrNull;

  /// Follows the view of [sessionId] and [subagent] from now on: what was
  /// held of another goes, until that view's `Reset`.
  void follow(String sessionId, String? subagent) {
    if (sessionId == _sessionId && subagent == _subagent) return;
    _sessionId = sessionId;
    _subagent = subagent;
    _rows = null;
    _search = null;
    _rev = null;
    notifyListeners();
  }

  void _take(TimelineShown shown) {
    switch (shown) {
      case TimelineShownReset(
        :final sessionId,
        :final subagent,
        :final rev,
        :final rows,
        :final search,
      ):
        if (sessionId != _sessionId || subagent != _subagent) return;
        _rows = rows;
        _search = search;
        _rev = rev;
      case TimelineShownPatch(
        :final sessionId,
        :final subagent,
        :final base,
        :final rev,
        :final splices,
        :final search,
      ):
        if (sessionId != _sessionId || subagent != _subagent) return;
        final rows = _rows;
        // Waiting for a Reset: it replaces whatever this would change.
        if (rows == null || _rev == null) return;
        if (base != _rev) {
          _rev = null;
          onLost();
          return;
        }
        _rows = spliced(rows, splices);
        _search = switch (search) {
          SearchChangeClosed() => null,
          SearchChangeOpen(:final search) => search,
          // Same; rinf's classes aren't sealed.
          _ => _search,
        };
        _rev = rev;
      // rinf's classes aren't sealed: nothing else comes.
      case _:
        return;
    }
    notifyListeners();
  }

  @override
  void dispose() {
    unawaited(_subscription.cancel());
    super.dispose();
  }
}

/// [rows] changed by [splices], in order, as a new list; [rows] stays as
/// it was.
@visibleForTesting
List<TimelineRow> spliced(List<TimelineRow> rows, List<RowSplice> splices) {
  final out = List.of(rows);
  for (final RowSplice(:at, :removed, :inserted) in splices) {
    out.replaceRange(at, at + removed, inserted);
  }
  return out;
}
