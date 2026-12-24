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

/// What the storage page lists, as its chip says it.
String storageGroupingLabel(StorageGroupingView grouping) => switch (grouping) {
  StorageGroupingView.sessions => 'By session',
  StorageGroupingView.blobs => 'Largest blobs',
  StorageGroupingView.shellRuns => 'Shell runs',
};

/// The days the usage page counts, as its chip says them.
String usageSpanLabel(UsageSpanView span) => switch (span) {
  UsageSpanView.today => 'Today',
  UsageSpanView.week => '7 days',
  UsageSpanView.month => '30 days',
  UsageSpanView.all => 'All',
};

/// What the usage page's rows are, as its chip says it.
String usageGroupingLabel(UsageGroupingView grouping) => switch (grouping) {
  UsageGroupingView.day => 'By day',
  UsageGroupingView.session => 'By session',
  UsageGroupingView.workdir => 'By directory',
  UsageGroupingView.model => 'By model',
};

/// Which sessions the session list shows, as its tab says it.
String listKindLabel(ListKindView list) => switch (list) {
  ListKindView.active => 'Active',
  ListKindView.archived => 'Archived',
  ListKindView.all => 'All',
};

/// The approvals panel's short button for approving always: the rule it
/// grants is the line above it.
String alwaysRuleLabel(AlwaysRule rule) => switch (rule) {
  AlwaysRule.one => 'Always allow',
  AlwaysRule.pick => 'Always allow…',
};

/// When tool details download, as settings names it.
String blobPolicyLabel(BlobPolicyView policy) => switch (policy) {
  BlobPolicyView.onDemand => 'When opened',
  BlobPolicyView.eager => 'Right away',
};

/// What a download policy costs, under its name.
String blobPolicyDetail(BlobPolicyView policy) => switch (policy) {
  BlobPolicyView.onDemand =>
    'Saves data and space; opening one needs a connection the first time',
  BlobPolicyView.eager => 'Ready offline; uses more data and disk',
};

/// What the user says the safety check got wrong, as its feedback asks it.
String safetyJudgmentLabel(SafetyJudgmentView judgment) => switch (judgment) {
  SafetyJudgmentView.shouldApprove => 'Should have been approved',
  SafetyJudgmentView.shouldAsk => 'Should have asked',
};

/// A row menu's Copy, by what it takes.
String copyOfferLabel(CopyOffer copy) => switch (copy) {
  CopyOffer.text => 'Copy',
  CopyOffer.output => 'Copy output',
};
