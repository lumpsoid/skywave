import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/highlight.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef SearchChannel = PageChannel<SearchShown, SearchIntent>;

/// How long typing must pause before the query is searched.
const searchAfter = Duration(milliseconds: 250);

/// Search: the hits of a query over every session, or over the one the page
/// was opened from (its chip drops the scope). Rust runs each search and sends
/// the hits; a tap on one opens its session at the item.
class SearchPage extends StatefulWidget {
  const SearchPage({
    required this.channel,
    required this.link,
    required this.sessionId,
    required this.onTop,
    required this.onBack,
    required this.onOpenHit,
    super.key,
  });

  final SearchChannel channel;
  final AppBarLink link;

  /// The one session to search at first; null for every session.
  final String? sessionId;

  /// Nothing covers the page. Back on top, it searches again: the sessions
  /// may have changed.
  final bool onTop;
  final VoidCallback onBack;

  /// Opens a hit; `query` is the one it matches.
  final void Function(SearchHitRow hit, String query) onOpenHit;

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: a new page's `Open` can come
  /// before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<SearchShown> _subscription;

  final _query = TextEditingController();

  /// The field is the user's: Rust's query fills it once, unless something was
  /// typed before the first screen.
  bool _filled = false;

  /// Runs while typing has not paused.
  Timer? _typing;

  /// The last screen Rust sent; null before the answer to `Open`.
  SearchShownHits? _shown;

  /// Why the last intent failed, shown until the user's next one.
  String? _failure;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void didUpdateWidget(SearchPage old) {
    super.didUpdateWidget(old);
    if (widget.onTop && !old.onTop) _search();
  }

  @override
  void dispose() {
    _typing?.cancel();
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(SearchIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    _query.dispose();
    super.dispose();
  }

  /// Opens on what the page shows: a restarted hub knows neither the scope nor
  /// the query.
  void _open() {
    final shown = _shown;
    widget.channel.send(
      SearchIntentOpen(
        epoch: widget.channel.epoch.value,
        visit: _visit,
        sessionId: shown == null ? widget.sessionId : shown.scope?.sessionId,
        query: _filled ? _query.text : null,
      ),
    );
  }

  void _onShown(SearchShown shown) => setState(() {
    switch (shown) {
      case SearchShownFailed(:final message):
        _failure = message;
      case final SearchShownHits hits:
        _shown = hits;
        if (!_filled) _query.text = hits.query;
        _filled = true;
    }
  });

  void _send(SearchIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  void _onTyped(String text) {
    _filled = true;
    _typing?.cancel();
    if (text.isEmpty) {
      _search();
    } else {
      _typing = Timer(searchAfter, _search);
    }
  }

  void _search() {
    _typing?.cancel();
    _send(SearchIntentSearch(query: _query.text));
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final match = MatchStyle.of(context).match;
    final shown = _shown;
    final scope = shown?.scope;
    final scoped = shown == null ? widget.sessionId != null : scope != null;
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: TextField(
          controller: _query,
          autofocus: true,
          decoration: InputDecoration(
            hintText: scoped ? 'Search this session' : 'Search all sessions',
            border: InputBorder.none,
          ),
          onChanged: _onTyped,
        ),
      ),
      body: ReadableWidth(
        child: Column(
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            if (scope != null)
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: Chip(
                    label: Text('In: ${scope.title}'),
                    deleteButtonTooltipMessage: 'Search all sessions',
                    onDeleted: () =>
                        _send(const SearchIntentSearchEverywhere()),
                  ),
                ),
              ),
            if (shown?.status case final status?)
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
                child: Text(status, style: muted),
              ),
            Expanded(
              child: ListView(
                children: [
                  for (final row in shown?.hits ?? const <SearchHitRow>[])
                    ListTile(
                      key: Key('hit-${row.sessionId}-${row.at}'),
                      title: Text.rich(
                        TextSpan(
                          children: highlighted(
                            row.snippet,
                            row.matched,
                            match,
                          ),
                        ),
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                      ),
                      subtitle: Text(
                        [
                          row.kindLabel,
                          if (!scoped) row.sessionTitle,
                          row.timeLabel,
                        ].join(' · '),
                      ),
                      onTap: () => widget.onOpenHit(row, shown!.foundQuery),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
