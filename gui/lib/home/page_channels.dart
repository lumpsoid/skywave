import 'package:flutter/foundation.dart';

/// Every page's channel with Rust, one field each, built once in `main`.
/// The pages still on `Holders` have none yet.
class PageChannels {
  const PageChannels({required this.epoch});

  /// The failure epoch every channel shares; see `PageChannel.epoch`.
  final ValueListenable<int> epoch;
}
