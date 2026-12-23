import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/screen/screen_holder.dart';
import 'package:skywave_gui/session/app_screen_holder.dart';
import 'package:skywave_gui/session/shell_holder.dart';

/// One holder per Rust signal, created once at start and kept for the
/// app's lifetime. Each subscribes in [connect], before `Boot` goes out,
/// so nothing Rust sends after boot is missed.
class Holders {
  Holders({required EffectSink effects}) : effects = EffectsListener(effects) {
    screen.addListener(() {
      if (screen.screen case final update?) routes.show(update);
    });
  }

  final screen = ScreenHolder();
  final shell = ShellHolder();
  final appScreen = AppScreenHolder();
  final EffectsListener effects;

  /// The pages of the app, those Rust navigates to among them.
  final routes = RouteStack();

  void connect() {
    screen.connect();
    shell.connect();
    appScreen.connect();
    effects.connect();
  }
}
