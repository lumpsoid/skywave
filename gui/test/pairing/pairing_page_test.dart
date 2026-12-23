import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/pairing/qr_scan.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const _empty = PairingFilledView(
  address: '',
  code: '',
  fingerprint: '',
  rev: 1,
);
const _filled = PairingFilledView(
  address: 'h:7443',
  code: 'ABCDE12345',
  fingerprint: 'ab:cd',
  rev: 2,
);

PairingShownForm _form({
  PairingFilledView filled = _empty,
  PairingProblemsView problems = const PairingProblemsView(),
  PairingAttemptView attempt = const PairingAttemptViewNone(),
  PairedWithView? paired,
}) => PairingShownForm(
  filled: filled,
  problems: problems,
  attempt: attempt,
  paired: paired,
);

const _address = Key('pair-address');
const _code = Key('pair-code');
const _fingerprint = Key('pair-fingerprint');

const _uri = 'skywave://pair?addr=h%3A7443&code=ABCDE12345&fp=ab';

TextField _field(WidgetTester tester, Key key) =>
    tester.widget<TextField>(find.byKey(key));

String _text(WidgetTester tester, Key key) =>
    _field(tester, key).controller!.text;

void main() {
  late StreamController<PairingShown> shown;
  late ValueNotifier<int> epoch;
  late List<PairingIntent> sent;
  late int backs;
  late int paired;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    backs = 0;
    paired = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Future<void> show(WidgetTester tester, PairingShown next) async {
    shown.add(next);
    await tester.pump();
  }

  /// Shows the page with [form], and drops the `Open` it sends, which it
  /// returns.
  Future<PairingIntentOpen> pump(
    WidgetTester tester, {
    PairingShownForm? form,
    bool first = false,
    ScanQr? scan,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        home: PairingPage(
          link: silentLink(),
          channel: PairingChannel(
            shown: shown.stream,
            send: sent.add,
            epoch: epoch,
          ),
          onBack: first ? null : () => backs++,
          onPaired: () => paired++,
          scan: scan,
        ),
      ),
    );
    final open = sent.single as PairingIntentOpen;
    sent.clear();
    await show(tester, form ?? _form());
    return open;
  }

  testWidgets('it opens again for a new epoch and closes its own visit', (
    tester,
  ) async {
    final open = await pump(tester);
    expect(open.epoch, 3);
    epoch.value = 4;
    expect(sent.last, PairingIntentOpen(epoch: 4, visit: open.visit));
    await tester.pumpWidget(const SizedBox());
    expect(sent.last, PairingIntentClose(visit: open.visit));
  });

  testWidgets('Pair sends the three fields and the rev they started from', (
    tester,
  ) async {
    await pump(tester);
    await tester.enterText(find.byKey(_address), 'h:7443');
    await tester.enterText(find.byKey(_code), 'ABCDE12345');
    await tester.enterText(find.byKey(_fingerprint), 'ab:cd');
    sent.clear();
    await tester.tap(find.text('Pair'));
    expect(sent, [
      const PairingIntentSubmit(
        rev: 1,
        address: 'h:7443',
        code: 'ABCDE12345',
        fingerprint: 'ab:cd',
      ),
    ]);
  });

  testWidgets('a paste goes to Rust with its field; typing does not', (
    tester,
  ) async {
    await pump(tester);
    for (final (key, field) in [
      (_address, PairingFieldView.address),
      (_code, PairingFieldView.code),
      (_fingerprint, PairingFieldView.fingerprint),
    ]) {
      sent.clear();
      await tester.enterText(find.byKey(key), _uri);
      expect(sent, [PairingIntentPasted(field: field, text: _uri)]);
    }

    await tester.enterText(find.byKey(_address), '');
    sent.clear();
    await tester.enterText(find.byKey(_address), 'h');
    await tester.enterText(find.byKey(_address), 'ho');
    expect(sent, isEmpty);
  });

  testWidgets('only a new rev overwrites the fields', (tester) async {
    await pump(tester);
    await tester.enterText(find.byKey(_address), 'mine');
    await show(
      tester,
      _form(attempt: const PairingAttemptViewFailed(label: 'Failed: code.')),
    );
    expect(_text(tester, _address), 'mine');
    expect(find.text('Failed: code.'), findsOneWidget);

    await show(tester, _form(filled: _filled));
    expect(_text(tester, _address), 'h:7443');
    expect(_text(tester, _code), 'ABCDE12345');
    expect(_text(tester, _fingerprint), 'ab:cd');
    expect(find.text('Failed: code.'), findsNothing);
  });

  testWidgets('a refused field says why under it', (tester) async {
    await pump(tester);
    await show(
      tester,
      _form(problems: const PairingProblemsView(code: 'Not a pairing link.')),
    );
    expect(_field(tester, _code).decoration!.errorText, 'Not a pairing link.');
    expect(_field(tester, _address).decoration!.errorText, isNull);
    expect(_field(tester, _fingerprint).decoration!.errorText, isNull);
    expect(find.text('Not a pairing link.'), findsOneWidget);
  });

  testWidgets('the form waits for an attempt', (tester) async {
    await pump(tester, scan: () async => null);
    bool enabled(String label) => tester
        .widget<ButtonStyleButton>(
          find.ancestor(
            of: find.text(label),
            matching: find.bySubtype<ButtonStyleButton>(),
          ),
        )
        .enabled;
    expect(enabled('Pair'), isTrue);

    await show(
      tester,
      _form(attempt: const PairingAttemptViewInProgress(label: 'Pairing…')),
    );
    expect(find.text('Pairing…'), findsOneWidget);
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    expect(enabled('Pair'), isFalse);
    expect(enabled('Scan QR code'), isFalse);
    for (final key in [_address, _code, _fingerprint]) {
      expect(_field(tester, key).enabled, isFalse);
    }
  });

  testWidgets('re-pairing says who this device is, and Back goes back', (
    tester,
  ) async {
    const old = PairedWithView(device: 'dev-1', server: 'srv:7443');
    await pump(tester, form: _form(paired: old));
    expect(find.text('Currently paired as dev-1'), findsOneWidget);
    expect(find.textContaining('srv:7443'), findsOneWidget);
    await tester.tap(find.byType(BackButton));
    expect(backs, 1);
  });

  testWidgets('only a paired device is told, beside Pair, what another server '
      'drops', (tester) async {
    final drops = find.byKey(const Key('pair-drops'));
    const old = PairedWithView(device: 'dev-1', server: 'srv:7443');
    await pump(tester, form: _form(paired: old));
    final said = tester.widget<Text>(drops).data!;
    expect(
      said,
      allOf(
        contains(
          "another server drops this device's sessions, drafts and "
          'unsent messages',
        ),
        contains('the same server keeps them'),
      ),
    );
    final pair = find.widgetWithText(FilledButton, 'Pair');
    final gap = tester.getTopLeft(pair).dy - tester.getBottomLeft(drops).dy;
    expect(gap, inInclusiveRange(0, 24));

    await show(tester, _form());
    expect(drops, findsNothing);
  });

  testWidgets('a first pairing has no back; paired, it says so once', (
    tester,
  ) async {
    await pump(tester, first: true);
    expect(find.byType(BackButton), findsNothing);
    await show(tester, const PairingShownPaired());
    expect(paired, 1);
  });

  testWidgets('a scan goes to Rust; cancelling sends nothing', (tester) async {
    String? scanned;
    await pump(tester, scan: () async => scanned);
    await tester.tap(find.text('Scan QR code'));
    await tester.pump();
    expect(sent, isEmpty, reason: 'cancelled');

    scanned = 'https://example.com';
    await tester.tap(find.text('Scan QR code'));
    await tester.pump();
    expect(sent, [PairingIntentScanned(text: scanned)]);

    // It stays over a form Rust sends by itself, until the next intent.
    await show(tester, const PairingShownFailed(message: 'Not used.'));
    await show(tester, _form());
    expect(find.text('Not used.'), findsOneWidget);
    await tester.tap(find.text('Scan QR code'));
    await tester.pump();
    expect(find.text('Not used.'), findsNothing);
  });

  testWidgets('without a scanner there is no scan button', (tester) async {
    await pump(tester);
    expect(find.text('Scan QR code'), findsNothing);
  });
}
