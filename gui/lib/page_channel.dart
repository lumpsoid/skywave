import 'package:flutter/foundation.dart';

/// One page's channel pair with Rust. Tests build one from a stream they
/// feed and a list that records what was sent.
class PageChannel<Shown, Intent> {
  const PageChannel({
    required this.shown,
    required this.send,
    required this.epoch,
  });

  final Stream<Shown> shown;
  final void Function(Intent intent) send;

  /// The last failure of Rust's hub, which the page's `Open` carries. When
  /// it changes, a page on screen sends `Open` again: the hub that knew it
  /// is gone, and the next one drops every intent sent before that `Open`.
  final ValueListenable<int> epoch;
}
