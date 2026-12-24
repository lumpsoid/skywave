import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/home/route_stack.dart';

/// What lives for the app's lifetime, created once at start. The effects
/// subscribe in [connect], before `Boot` goes out, so nothing Rust sends
/// after boot is missed.
class Holders {
  Holders({required EffectSink effects}) : effects = EffectsListener(effects);

  final EffectsListener effects;

  /// The pages of the app.
  final routes = RouteStack();

  void connect() {
    effects.connect();
  }
}
