// The words for the value enums Rust sends, all here (ARCH-CORE-HEAD.md C1).

import 'package:skywave_gui/src/bindings/bindings.dart';

/// What a session's agent does, in a word.
String agentStateLabel(AgentState state) => switch (state) {
  AgentState.idle => 'idle',
  AgentState.creating => 'creating',
  AgentState.working => 'working',
  AgentState.awaitingApproval => 'approval',
  AgentState.errored => 'error',
  AgentState.stopped => 'stopped',
};

/// A worktree's tag, as its chip says it.
String worktreeTagLabel(WorktreeTagView tag) => switch (tag) {
  WorktreeTagView.main => 'main',
  WorktreeTagView.missing => 'missing',
  WorktreeTagView.uncommittedChanges => 'uncommitted changes',
  WorktreeTagView.statusUnknown => 'status unknown',
  WorktreeTagView.merged => 'merged',
  WorktreeTagView.notMerged => 'not merged',
};
