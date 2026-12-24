import 'package:flutter/foundation.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The re-pair notice, handed down by the `LinkPage` to what covers the pages
/// with it. A listenable of its own: a ping changes the link but not the
/// notice, and must not rebuild the pages.
class LinkRepair {
  const LinkRepair({
    required this.notice,
    required this.onRetry,
    required this.onDismiss,
  });

  /// Null while pairing again is not called for, or the user dismissed it.
  final ValueListenable<RepairNoticeView?> notice;
  final VoidCallback onRetry;

  /// Hides the notice with this title.
  final void Function(String title) onDismiss;
}
