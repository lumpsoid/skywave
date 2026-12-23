import 'package:flutter/foundation.dart';
import 'package:skywave_gui/crop/crop_lines_holder.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/link/link_holder.dart';
import 'package:skywave_gui/screen/screen_holder.dart';
import 'package:skywave_gui/session/app_screen_holder.dart';
import 'package:skywave_gui/session/search_holder.dart';
import 'package:skywave_gui/session/shell_holder.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/workdir/workdir_text_holder.dart';

/// One holder per Rust signal, created once at start and kept for the
/// app's lifetime. Each subscribes in [connect], before `Boot` goes out,
/// so nothing Rust sends after boot is missed.
class Holders {
  Holders({required EffectSink effects}) : effects = EffectsListener(effects) {
    screen.addListener(_closeLocalPages);
  }

  final link = LinkHolder();
  final screen = ScreenHolder();
  final timeline = TimelineHolder();
  final shell = ShellHolder();
  final appScreen = AppScreenHolder();
  final search = SearchHolder();
  final cropLines = CropLinesHolder();
  final workdirText = WorkdirTextHolder();
  final EffectsListener effects;

  /// Whether Settings' notifications page is open. It is a Flutter-local
  /// page, so this is the only state it has; see [_closeLocalPages].
  final notificationsOpen = ValueNotifier<bool>(false);

  /// Whether the worktrees page is open over the session list. Rust's screen
  /// stays the list under it; see [_closeLocalPages].
  final worktreesOpen = ValueNotifier<bool>(false);

  /// Leaving the screen a local page goes over closes the page, so that
  /// coming back shows Settings, or the session list, itself.
  void _closeLocalPages() {
    final shown = screen.screen?.screen;
    if (shown is! ScreenViewSettings) notificationsOpen.value = false;
    if (shown is! ScreenViewSessionList) worktreesOpen.value = false;
  }

  void connect() {
    link.connect();
    screen.connect();
    timeline.connect();
    shell.connect();
    appScreen.connect();
    search.connect();
    cropLines.connect();
    workdirText.connect();
    effects.connect();
  }
}
