import 'package:flutter/foundation.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The link for a page's app bar, handed down by the `LinkPage` above it. A
/// listenable, because a ping changes the link: only what shows it rebuilds,
/// not the page.
class AppBarLink {
  const AppBarLink({
    required this.shown,
    required this.onRetry,
    required this.onApprovals,
  });

  /// The last link Rust sent; null before the first.
  final ValueListenable<LinkShownLink?> shown;
  final VoidCallback onRetry;

  /// Opens the page with every waiting approval.
  final VoidCallback onApprovals;
}
