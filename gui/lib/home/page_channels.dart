import 'package:skywave_gui/worktrees/worktrees_page.dart';

/// Every page's channel with Rust, one field each, built once in `main`.
/// The pages still on `Holders` have none yet.
class PageChannels {
  const PageChannels({required this.worktrees});

  final WorktreesChannel worktrees;
}
