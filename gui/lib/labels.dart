// The words for the value enums Rust sends, all here (ARCH-CORE-HEAD.md C1).

import 'package:skywave_gui/src/bindings/bindings.dart';

/// A worktree's tag, as its chip says it.
String worktreeTagLabel(WorktreeTagView tag) => switch (tag) {
  WorktreeTagView.main => 'main',
  WorktreeTagView.missing => 'missing',
  WorktreeTagView.uncommittedChanges => 'uncommitted changes',
  WorktreeTagView.statusUnknown => 'status unknown',
  WorktreeTagView.merged => 'merged',
  WorktreeTagView.notMerged => 'not merged',
};
