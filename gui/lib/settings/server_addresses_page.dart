import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef ServerAddressesChannel =
    PageChannel<ServerAddressesShown, ServerAddressesIntent>;

/// Server addresses: where the paired server is reached. A field on top
/// connects to a new address; under it, the one in use with the link's
/// state, then the others the server was reached by, one tap to switch
/// back and one to forget, and the one forgotten last, to put back. Only the
/// address changes; the pairing stays.
///
/// It shows the latest screen Rust sent and sends what the user did. The
/// field's text is the user's until Rust took it (`fieldRev`).
class ServerAddressesPage extends StatefulWidget {
  const ServerAddressesPage({
    required this.channel,
    required this.link,
    required this.onBack,
    super.key,
  });

  final ServerAddressesChannel channel;
  final AppBarLink link;
  final VoidCallback onBack;

  @override
  State<ServerAddressesPage> createState() => _ServerAddressesPageState();
}

class _ServerAddressesPageState extends State<ServerAddressesPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<ServerAddressesShown> _subscription;
  final _address = TextEditingController();

  /// The last addresses Rust sent; null before the answer to `Open`.
  ServerAddressesShownAddresses? _screen;

  /// The `fieldRev` the field's text stands at; null until the answer to
  /// `Open`, as a hub that started again counts from the start.
  int? _fieldRev;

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
    widget.channel.send(ServerAddressesIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    _address.dispose();
    super.dispose();
  }

  void _open() {
    _fieldRev = null;
    widget.channel.send(
      ServerAddressesIntentOpen(
        epoch: widget.channel.epoch.value,
        visit: _visit,
      ),
    );
  }

  void _onShown(ServerAddressesShown shown) {
    switch (shown) {
      case ServerAddressesShownFailed(:final message):
        setState(() => _failure = message);
      case final ServerAddressesShownAddresses screen:
        if (_fieldRev case final rev? when rev != screen.fieldRev) {
          _address.clear();
        }
        _fieldRev = screen.fieldRev;
        setState(() => _screen = screen);
    }
  }

  void _send(ServerAddressesIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  void _connect() {
    if (_screen case final screen?) {
      _send(
        ServerAddressesIntentConnect(
          fieldRev: screen.fieldRev,
          address: _address.text,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final screen = _screen;
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(
          title: const Text('Server addresses'),
          link: widget.link,
        ),
        actions: [ApprovalsButton(link: widget.link)],
      ),
      body: ReadableWidth(
        child: Column(
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: TextField(
                      key: const Key('server-address-field'),
                      controller: _address,
                      keyboardType: TextInputType.url,
                      autocorrect: false,
                      decoration: InputDecoration(
                        labelText: 'host:port',
                        helperText:
                            'The same server at another address; no '
                            're-pairing.',
                        errorText: screen?.problem,
                        errorMaxLines: 3,
                      ),
                      onSubmitted: (_) => _connect(),
                    ),
                  ),
                  const SizedBox(width: 12),
                  Padding(
                    padding: const EdgeInsets.only(top: 8),
                    child: FilledButton(
                      key: const Key('connect-address'),
                      onPressed: _connect,
                      child: const Text('Connect'),
                    ),
                  ),
                ],
              ),
            ),
            Expanded(
              child: ListView(
                children: [if (screen != null) ..._addresses(theme, screen)],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _addresses(
    ThemeData theme,
    ServerAddressesShownAddresses screen,
  ) => [
    ListTile(
      key: const Key('current-address'),
      leading: const Icon(Icons.check_circle),
      title: SelectableText(screen.current),
      subtitle: ListenableBuilder(
        listenable: widget.link.shown,
        builder: (context, _) =>
            Text(widget.link.shown.value?.connectionLabel ?? 'Not known yet'),
      ),
    ),
    for (final address in screen.others)
      ListTile(
        key: Key('switch-address-$address'),
        leading: const Icon(Icons.radio_button_unchecked),
        title: Text(address),
        onTap: () => _send(ServerAddressesIntentSwitch(address: address)),
        trailing: IconButton(
          key: Key('forget-address-$address'),
          icon: const Icon(Icons.close),
          tooltip: 'Forget this address',
          onPressed: () => _send(ServerAddressesIntentForget(address: address)),
        ),
      ),
    if (screen.forgotten case final forgotten?)
      ListTile(
        key: const Key('forgotten-address'),
        title: Text(
          'Forgot $forgotten',
          style: TextStyle(color: theme.colorScheme.onSurfaceVariant),
        ),
        trailing: TextButton(
          key: const Key('undo-forget'),
          onPressed: () =>
              _send(ServerAddressesIntentUndoForget(address: forgotten)),
          child: const Text('Undo'),
        ),
      ),
    if (screen.others.isEmpty)
      Padding(
        padding: const EdgeInsets.all(16),
        child: Text(
          'An address you switch away from is kept here, '
          'to switch back in one tap.',
          style: theme.textTheme.bodyMedium?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      ),
  ];
}
