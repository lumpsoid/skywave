import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef NotificationsChannel =
    PageChannel<NotificationsShown, NotificationsIntent>;

/// Settings → Notifications: the switches for this device's notifications,
/// all of them or per kind. The `RouteStack` holds it over Settings while it
/// is open, and [onBack] closes it.
///
/// It shows the latest switches Rust sent and sends each turn of one.
class NotificationsPage extends StatefulWidget {
  const NotificationsPage({
    required this.channel,
    required this.onBack,
    super.key,
  });

  final NotificationsChannel channel;
  final VoidCallback onBack;

  @override
  State<NotificationsPage> createState() => _NotificationsPageState();
}

class _NotificationsPageState extends State<NotificationsPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<NotificationsShown> _subscription;

  /// The last switches Rust sent; null before the answer to `Open`.
  NotificationsShownSwitches? _switches;

  /// Why the last intent failed, shown until the user's next one.
  String? _failure;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void dispose() {
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(NotificationsIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    NotificationsIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(NotificationsShown shown) => setState(() {
    switch (shown) {
      case NotificationsShownFailed(:final message):
        _failure = message;
      case final NotificationsShownSwitches switches:
        _switches = switches;
    }
  });

  void Function(bool) _turn(NotificationSwitchView which) => (on) {
    setState(() => _failure = null);
    widget.channel.send(NotificationsIntentTurn(which: which, on: on));
  };

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        title: const Text('Notifications'),
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            Expanded(
              child: ListView(
                children: [
                  if (_switches case final switches?) ..._tiles(switches),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _tiles(NotificationsShownSwitches switches) {
    void Function(bool)? turnKind(NotificationSwitchView which) =>
        switches.kindsEnabled ? _turn(which) : null;
    return [
      SwitchListTile(
        key: const Key('notify-all'),
        title: const Text('Notifications'),
        subtitle: const Text('System notifications on this device.'),
        value: switches.all,
        onChanged: _turn(NotificationSwitchView.all),
      ),
      SwitchListTile(
        key: const Key('notify-approvals'),
        title: const Text('Approvals'),
        subtitle: const Text('An agent waits for an approval or an answer.'),
        value: switches.approvals,
        onChanged: turnKind(NotificationSwitchView.approvals),
      ),
      SwitchListTile(
        key: const Key('notify-idle'),
        title: const Text('Agent idle'),
        subtitle: const Text(
          "An agent finished all its work, background tasks included. "
          "Loops don't count.",
        ),
        value: switches.idle,
        onChanged: turnKind(NotificationSwitchView.idle),
      ),
      SwitchListTile(
        key: const Key('notify-shell'),
        title: const Text('Long shell runs'),
        subtitle: const Text(
          'A shell command you ran for 10 seconds or more finished.',
        ),
        value: switches.shell,
        onChanged: turnKind(NotificationSwitchView.shell),
      ),
    ];
  }
}
