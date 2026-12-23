import 'package:skywave_gui/src/bindings/bindings.dart';

/// Which page shows a screen Rust sent; one per [ScreenView] variant.
enum ScreenKind {
  unpaired,
  sessionList,
  session,
  serverAddresses,
  usage,
  storage,
  usageLimits,
  sessionInfo,
  workdir,
  crop,
  approvals,
  search,
}

extension ScreenViewKind on ScreenView {
  /// The page for this screen. rinf's classes aren't sealed, so a variant
  /// missing here is null.
  ScreenKind? get kind => switch (this) {
    ScreenViewUnpaired() => ScreenKind.unpaired,
    ScreenViewSessionList() => ScreenKind.sessionList,
    ScreenViewSession() => ScreenKind.session,
    ScreenViewServerAddresses() => ScreenKind.serverAddresses,
    ScreenViewUsage() => ScreenKind.usage,
    ScreenViewStorage() => ScreenKind.storage,
    ScreenViewUsageLimits() => ScreenKind.usageLimits,
    ScreenViewSessionInfo() => ScreenKind.sessionInfo,
    ScreenViewWorkdir() => ScreenKind.workdir,
    ScreenViewCrop() => ScreenKind.crop,
    ScreenViewApprovals() => ScreenKind.approvals,
    ScreenViewSearch() => ScreenKind.search,
    _ => null,
  };
}
