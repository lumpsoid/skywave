import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:path_provider/path_provider.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Where boot stands, as Rust last reported it.
sealed class BootStatus {
  const BootStatus();
}

/// [Boot] sent, no answer yet.
final class BootPending extends BootStatus {
  const BootPending();
}

/// Rust opened the core and runs the hub task; [start] is the page at the
/// bottom of the app's stack.
final class BootReady extends BootStatus {
  const BootReady(this.start);

  final StartPageView start;
}

/// Rust could not open the core, or its hub stopped; [message] says why.
/// [unreadable]: the local data is from another build or damaged, so a
/// retry alone fails again and resetting it is offered. [crashed]: the hub
/// panicked after booting ([HubFailed]); booting again restarts it.
final class BootError extends BootStatus {
  const BootError(
    this.message, {
    this.unreadable = false,
    this.crashed = false,
  });

  final String message;
  final bool unreadable;
  final bool crashed;
}

/// Whether Rust has booted. Created at start, lives for the app's lifetime.
class BootHolder extends ChangeNotifier {
  /// [send] carries the answer to [HubFailed]; tests record it.
  BootHolder({this._send = sendToRust});

  final SendIntent _send;
  StreamSubscription<void>? _booted;
  StreamSubscription<void>? _failed;
  StreamSubscription<void>? _crashed;

  BootStatus get status => _status;
  BootStatus _status = const BootPending();

  /// The epoch of the last [HubFailed], 0 before any: what each page's
  /// `Open` carries.
  ValueListenable<int> get epoch => _epoch;
  final _epoch = ValueNotifier<int>(0);

  /// Subscribes to Rust's answers, then sends the first [Boot].
  Future<void> connect() async {
    _booted = Booted.rustSignalStream.listen(
      (pack) => booted(pack.message.start),
    );
    _failed = BootFailed.rustSignalStream.listen(
      (pack) => fail(pack.message.message, unreadable: pack.message.unreadable),
    );
    _crashed = HubFailed.rustSignalStream.listen(
      (pack) => crashed(pack.message.message, epoch: pack.message.epoch),
    );
    await boot();
  }

  /// Sends [Boot] with the app's support directory and this device's name.
  /// Also the retry after a failure; with [resetReplica], Rust first drops
  /// the local replica so it syncs again from the server.
  Future<void> boot({bool resetReplica = false}) async {
    _set(const BootPending());
    try {
      final dir = await getApplicationSupportDirectory();
      Boot(
        dir: dir.path,
        deviceName: deviceName(),
        resetReplica: resetReplica,
      ).sendSignalToRust();
    } on Exception catch (error) {
      fail('$error');
    }
  }

  /// Rust answered [Booted], starting on [start].
  void booted(StartPageView start) => _set(BootReady(start));

  /// Shows [message] instead of the startup page.
  void fail(String message, {bool unreadable = false}) =>
      _set(BootError(message, unreadable: unreadable));

  /// Rust answered [HubFailed]: its hub panicked with [panic] and closed
  /// the core; nothing sent reaches it until the next [Boot]. Answers at
  /// once with the failure's [epoch], before anything else is sent: Rust
  /// drops every intent sent before that answer, as meant for the hub that
  /// failed. Off screen with the background service running, Rust reopens
  /// the core itself and answers [Booted] (or [BootFailed]) unasked.
  void crashed(String panic, {required int epoch}) {
    _send(GuiIntentHubFailedSeen(epoch: epoch));
    _epoch.value = epoch;
    _set(
      BootError(
        'Skywave stopped after an internal error: $panic',
        crashed: true,
      ),
    );
  }

  void _set(BootStatus status) {
    _status = status;
    notifyListeners();
  }

  @override
  void dispose() {
    unawaited(_booted?.cancel());
    unawaited(_failed?.cancel());
    unawaited(_crashed?.cancel());
    _epoch.dispose();
    super.dispose();
  }
}

/// The name pairing shows the server: the host name on desktop. Mobile
/// host names say nothing ("localhost"), so those get the platform's name.
String deviceName() {
  if (Platform.isAndroid || Platform.isIOS) {
    return 'skywave on ${Platform.operatingSystem}';
  }
  return Platform.localHostname;
}
