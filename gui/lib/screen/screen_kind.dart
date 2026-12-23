import 'package:skywave_gui/src/bindings/bindings.dart';

/// Which page shows a screen Rust sent; one per [ScreenView] variant.
enum ScreenKind { unpaired, sessionList, session, search }

extension ScreenViewKind on ScreenView {
  /// The page for this screen. rinf's classes aren't sealed, so a variant
  /// missing here is null.
  ScreenKind? get kind => switch (this) {
    ScreenViewUnpaired() => ScreenKind.unpaired,
    ScreenViewSessionList() => ScreenKind.sessionList,
    ScreenViewSession() => ScreenKind.session,
    ScreenViewSearch() => ScreenKind.search,
    _ => null,
  };
}
