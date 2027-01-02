import 'dart:async';

import 'package:material_ui/material_ui.dart';

/// A navigator of [pages] that answers system back. What a page opened over
/// itself on this navigator (a bottom sheet, a menu) closes first, and alone;
/// only then is back the page's.
class PageNavigator extends StatefulWidget {
  const PageNavigator({
    required this.pages,
    required this.leavesApp,
    required this.onBack,
    required this.onPagePopped,
    super.key,
  });

  /// The pages, bottom first.
  final List<Page<void>> pages;

  /// Back on the page on top is not the app's to answer: it leaves it.
  final bool leavesApp;

  /// Back on the page on top, unless it [leavesApp].
  final VoidCallback onBack;

  /// The navigator popped the page on top by itself: Android's back swipe.
  final VoidCallback onPagePopped;

  @override
  State<PageNavigator> createState() => _PageNavigatorState();
}

class _PageNavigatorState extends State<PageNavigator> {
  late final _top = _TopRoute(_onTopChanged);
  late final List<NavigatorObserver> _observers = [_top];

  /// A sheet or a menu lies over the page on top.
  bool _covered = false;

  /// After the call: the navigator also tells of a change while it builds.
  void _onTopChanged({required bool isPage}) => scheduleMicrotask(() {
    if (mounted) setState(() => _covered = !isPage);
  });

  void _back() {
    if (_covered) {
      unawaited(_top.navigator?.maybePop());
    } else {
      widget.onBack();
    }
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: widget.leavesApp && !_covered,
    onPopInvokedWithResult: (didPop, _) {
      if (!didPop) _back();
    },
    child: Navigator(
      observers: _observers,
      pages: widget.pages,
      onDidRemovePage: (_) => widget.onPagePopped(),
    ),
  );
}

/// Tells whether the route on top of its navigator is a page, each time
/// another one comes on top.
class _TopRoute extends NavigatorObserver {
  _TopRoute(this.onChanged);

  final void Function({required bool isPage}) onChanged;

  @override
  void didChangeTop(
    Route<dynamic> topRoute,
    Route<dynamic>? previousTopRoute,
  ) => onChanged(isPage: topRoute.settings is Page);
}
