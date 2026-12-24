import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/session/look.dart' show monoText;
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/pairing/qr_scan.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef PairingChannel = PageChannel<PairingShown, PairingIntent>;

/// Pairing, first or again: the three fields `skywaved pair` printed,
/// Pair, and how the last attempt went.
///
/// The fields are the user's; they take Rust's values only when `rev` of
/// what it filled in changes (a pairing link filled them, a re-pair starts
/// from the address). Text pasted into a field also goes to Rust, which fills
/// the whole form from a `skywave://` link. With a [scan], so does the QR code
/// `skywaved pair` printed.
class PairingPage extends StatefulWidget {
  const PairingPage({
    required this.link,
    required this.channel,
    required this.onBack,
    required this.onPaired,
    this.scan,
    super.key,
  });

  final AppBarLink link;
  final PairingChannel channel;

  /// Null on a device never paired: there is nothing behind the page.
  final VoidCallback? onBack;

  /// The device paired, and Rust closed the page.
  final VoidCallback onPaired;

  /// The camera scanner, where the platform has one.
  final ScanQr? scan;

  @override
  State<PairingPage> createState() => _PairingPageState();
}

class _PairingPageState extends State<PairingPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<PairingShown> _subscription;

  late final _address = _field(PairingFieldView.address);
  late final _code = _field(PairingFieldView.code);
  late final _fingerprint = _field(PairingFieldView.fingerprint);

  /// The last form Rust sent; null before the answer to `Open`.
  PairingShownForm? _form;

  /// Why the last intent failed, shown until the user's next one.
  String? _failure;

  _PasteWatch _field(PairingFieldView field) => _PasteWatch(
    (text) => _send(PairingIntentPasted(field: field, text: text)),
  );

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
    widget.channel.send(PairingIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    for (final field in [_address, _code, _fingerprint]) {
      field.controller.dispose();
    }
    super.dispose();
  }

  void _open() => widget.channel.send(
    PairingIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(PairingShown shown) {
    switch (shown) {
      case PairingShownPaired():
        widget.onPaired();
      case PairingShownFailed(:final message):
        setState(() => _failure = message);
      case final PairingShownForm form:
        final filled = form.filled;
        if (filled.rev != _form?.filled.rev) {
          _address.set(filled.address);
          _code.set(filled.code);
          _fingerprint.set(filled.fingerprint);
        }
        setState(() => _form = form);
    }
  }

  void _send(PairingIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  Future<void> _scan(ScanQr scan) async {
    final text = await scan();
    if (text != null && mounted) _send(PairingIntentScanned(text: text));
  }

  void _submit() {
    if (_form case final form?) {
      _send(
        PairingIntentSubmit(
          rev: form.filled.rev,
          address: _address.controller.text,
          code: _code.controller.text,
          fingerprint: _fingerprint.controller.text,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final form = _form;
    final problems = form?.problems;
    final attempt = form?.attempt;
    // Before the first form too: it would overwrite what is typed.
    final enabled = form != null && attempt is! PairingAttemptViewInProgress;
    final onBack = widget.onBack;
    final theme = Theme.of(context);
    return Scaffold(
      appBar: AppBar(
        leading: onBack == null ? null : BackButton(onPressed: onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(
          title: const Text('Pair this device'),
          link: widget.link,
        ),
        actions: [ApprovalsButton(link: widget.link)],
      ),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          ReadableWidth(
            maxWidth: 560,
            child: AutofillGroup(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    widget.scan == null
                        ? 'Enter what `skywaved pair` printed on the server, '
                              'or paste its skywave:// link into any field.'
                        : 'Scan the QR code `skywaved pair` printed on the '
                              'server, or enter what it printed.',
                    style: theme.textTheme.bodyLarge,
                  ),
                  if (widget.scan case final scan?) ...[
                    const SizedBox(height: 12),
                    OutlinedButton.icon(
                      icon: const Icon(Icons.qr_code_scanner),
                      onPressed: enabled ? () => _scan(scan) : null,
                      label: const Text('Scan QR code'),
                    ),
                  ],
                  if (_failure case final failure?)
                    FailureNote(message: failure),
                  if (form?.paired case final paired?) ...[
                    const SizedBox(height: 12),
                    Card.outlined(
                      child: ListTile(
                        leading: const Icon(Icons.info_outline),
                        title: Text('Currently paired as ${paired.device}'),
                        subtitle: Text(paired.server),
                      ),
                    ),
                  ],
                  const SizedBox(height: 16),
                  TextField(
                    key: const Key('pair-address'),
                    controller: _address.controller,
                    onChanged: _address.changed,
                    enabled: enabled,
                    keyboardType: TextInputType.url,
                    textInputAction: TextInputAction.next,
                    autocorrect: false,
                    decoration: InputDecoration(
                      labelText: 'Address',
                      hintText: 'host:7443',
                      errorText: problems?.address,
                      errorMaxLines: 3,
                    ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    key: const Key('pair-code'),
                    controller: _code.controller,
                    onChanged: _code.changed,
                    enabled: enabled,
                    textInputAction: TextInputAction.next,
                    autocorrect: false,
                    textCapitalization: TextCapitalization.characters,
                    decoration: InputDecoration(
                      labelText: 'Code',
                      errorText: problems?.code,
                      errorMaxLines: 3,
                    ),
                  ),
                  const SizedBox(height: 12),
                  TextField(
                    key: const Key('pair-fingerprint'),
                    controller: _fingerprint.controller,
                    onChanged: _fingerprint.changed,
                    enabled: enabled,
                    textInputAction: TextInputAction.done,
                    autocorrect: false,
                    style: monoText,
                    decoration: InputDecoration(
                      labelText: 'Fingerprint',
                      errorText: problems?.fingerprint,
                      errorMaxLines: 3,
                    ),
                    onSubmitted: (_) => _submit(),
                  ),
                  const SizedBox(height: 16),
                  ..._attemptChildren(theme, attempt),
                  const SizedBox(height: 16),
                  if (form?.paired != null) ...[
                    Text(
                      "Pairing with another server drops this device's "
                      'sessions, drafts and unsent messages. Pairing with '
                      'the same server keeps them.',
                      key: const Key('pair-drops'),
                      style: theme.textTheme.bodyMedium,
                    ),
                    const SizedBox(height: 12),
                  ],
                  Align(
                    alignment: Alignment.centerRight,
                    child: FilledButton.icon(
                      icon: const Icon(Icons.link),
                      onPressed: enabled ? _submit : null,
                      label: const Text('Pair'),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  List<Widget> _attemptChildren(ThemeData theme, PairingAttemptView? attempt) {
    Widget status(String label, Color color) => Text(
      label,
      key: const Key('pair-status'),
      style: TextStyle(color: color),
    );
    return switch (attempt) {
      PairingAttemptViewInProgress(:final label) => [
        const LinearProgressIndicator(),
        const SizedBox(height: 8),
        status(label, theme.colorScheme.primary),
      ],
      PairingAttemptViewFailed(:final label) => [
        status(label, theme.colorScheme.error),
      ],
      _ => const [],
    };
  }
}

/// One field and what it held before the last edit, to tell a paste (more
/// than one character arriving at once, by keys, menu or keyboard app)
/// from typing.
class _PasteWatch {
  _PasteWatch(this.onPaste);

  final void Function(String text) onPaste;
  final controller = TextEditingController();
  String _last = '';

  /// Rust's value: not the user's input, so not a paste.
  void set(String text) {
    controller.text = text;
    _last = text;
  }

  /// The user changed the field to [text].
  void changed(String text) {
    final before = _last;
    _last = text;
    var start = 0;
    final shorter = text.length < before.length ? text.length : before.length;
    while (start < shorter &&
        text.codeUnitAt(start) == before.codeUnitAt(start)) {
      start++;
    }
    var end = 0;
    while (end < shorter - start &&
        text.codeUnitAt(text.length - 1 - end) ==
            before.codeUnitAt(before.length - 1 - end)) {
      end++;
    }
    final inserted = text.substring(start, text.length - end);
    if (inserted.length > 1) onPaste(inserted);
  }
}
