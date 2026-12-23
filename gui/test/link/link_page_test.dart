import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/link_page.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const _offline = 'Offline · server unreachable';

void main() {
  late StreamController<LinkShown> rust;
  late List<LinkIntent> sent;
  late List<String> opened;

  /// The re-pair notice's title at each build of what shows it.
  late List<String?> notices;
  late ValueNotifier<int> epoch;

  /// The link page over one page whose app bar shows the link.
  Future<void> pump(WidgetTester tester, {bool offersRetry = true}) async {
    rust = StreamController.broadcast(sync: true);
    addTearDown(rust.close);
    sent = [];
    opened = [];
    notices = [];
    epoch = ValueNotifier(0);
    await tester.pumpWidget(
      MaterialApp(
        home: LinkPage(
          channel: LinkChannel(
            shown: rust.stream,
            send: sent.add,
            epoch: epoch,
          ),
          onApprovals: () => opened.add('approvals'),
          onOpenSession: opened.add,
          builder: (context, link, repair) => Scaffold(
            appBar: AppBar(
              toolbarHeight: LinkTitle.toolbarHeight(context),
              flexibleSpace: LinkProgress(link: link),
              title: LinkTitle(
                title: const Text('work'),
                subtitle: const Text('~/src/work'),
                link: link,
                offersRetry: offersRetry,
              ),
              actions: [ApprovalsButton(link: link)],
            ),
            body: ValueListenableBuilder(
              key: const Key('body'),
              valueListenable: repair.notice,
              builder: (context, notice, _) {
                notices.add(notice?.title);
                return notice == null
                    ? const SizedBox.expand()
                    : TextButton(
                        onPressed: () => repair.onDismiss(notice.title),
                        onLongPress: repair.onRetry,
                        child: Text(notice.title),
                      );
              },
            ),
          ),
        ),
      ),
    );
    expect(sent.single, isA<LinkIntentOpen>());
  }

  Future<void> show(WidgetTester tester, LinkShown shown) async {
    rust.add(shown);
    // The progress line never settles, the banner's slide does.
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
  }

  Future<void> ctrl(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(key);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  }

  testWidgets('it opens again for a new epoch and closes its own visit', (
    tester,
  ) async {
    await pump(tester);
    final visit = (sent.single as LinkIntentOpen).visit;
    epoch.value = 3;
    expect(sent.last, LinkIntentOpen(epoch: 3, visit: visit));
    await tester.pumpWidget(const SizedBox());
    expect(sent.last, LinkIntentClose(visit: visit));
  });

  testWidgets('the status line takes the subtitle\'s place, moving nothing', (
    tester,
  ) async {
    await pump(tester);
    double top() => tester.getTopLeft(find.byKey(const Key('body'))).dy;
    await show(tester, link(LinkState.online));
    expect(find.text('~/src/work'), findsOneWidget);
    final before = top();
    for (final (state, status, busy) in [
      (LinkState.connecting, 'Connecting…', true),
      (LinkState.catchingUp, 'Syncing · 4/9', true),
      (LinkState.reconnecting, _offline, false),
    ]) {
      await show(tester, link(state, statusLabel: status));
      expect(find.text(status), findsOneWidget);
      expect(find.text('~/src/work'), findsNothing);
      expect(
        find.byKey(const Key('link-progress')),
        busy ? findsOneWidget : findsNothing,
      );
      expect(find.byKey(const Key('link-banner')), findsNothing);
      expect(top(), before);
    }
  });

  testWidgets('a tap on the offline line offers a retry, Ctrl+R is one', (
    tester,
  ) async {
    await pump(tester);
    await show(
      tester,
      link(LinkState.reconnecting, statusLabel: _offline, canRetry: true),
    );
    await ctrl(tester, LogicalKeyboardKey.keyR);
    expect(sent.last, const LinkIntentRetry());
    sent.clear();
    await tester.tap(find.byKey(const Key('link-status')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Retry now'));
    await tester.pumpAndSettle();
    expect(sent, [const LinkIntentRetry()]);
    expect(find.text('Retry now'), findsNothing, reason: 'the sheet closed');
  });

  testWidgets('a page with its own Retry offers none on the line', (
    tester,
  ) async {
    await pump(tester, offersRetry: false);
    await show(
      tester,
      link(LinkState.reconnecting, statusLabel: _offline, canRetry: true),
    );
    await tester.tap(find.byKey(const Key('link-status')));
    await tester.pumpAndSettle();
    expect(find.text('Retry now'), findsNothing);
  });

  testWidgets('the bell opens every approval, Ctrl+G the next', (tester) async {
    await pump(tester);
    await ctrl(tester, LogicalKeyboardKey.keyG);
    expect(opened, isEmpty);
    await show(
      tester,
      link(
        LinkState.online,
        elsewhere: const ApprovalsElsewhereView(
          count: 2,
          label: '2 approvals elsewhere',
          nextSessionId: 's2',
        ),
      ),
    );
    expect(find.text('2'), findsOneWidget);
    await tester.tap(find.byKey(const Key('approvals-elsewhere')));
    await ctrl(tester, LogicalKeyboardKey.keyG);
    expect(opened, ['approvals', 's2']);
  });

  testWidgets('the banner shows its lines and sends a dismissal by its words', (
    tester,
  ) async {
    await pump(tester);
    final banner = linkBanner(loggedOut: 'logged out', login: 'expires');
    await show(tester, link(LinkState.online, banner: banner));
    expect(
      tester.getTopLeft(find.text('logged out')).dy,
      lessThan(tester.getTopLeft(find.text('expires')).dy),
    );
    await tester.tap(find.byKey(const Key('login-dismiss')));
    expect(sent.last, const LinkIntentDismissLogin(warning: 'expires'));
    await show(tester, link(LinkState.online));
    expect(find.byKey(const Key('link-banner')), findsNothing);
  });

  testWidgets('the re-pair notice builds only when it changes, and is '
      'dismissed by its title', (tester) async {
    await pump(tester);
    LinkShownLink revoked(String connection) => link(
      LinkState.repairNeeded,
      connectionLabel: connection,
      repair: const RepairNoticeView(
        title: 'This device was revoked.',
        body: '',
        canRetry: true,
      ),
    );
    await show(tester, revoked('a'));
    await show(tester, revoked('b'));
    expect(notices, [null, 'This device was revoked.']);

    sent.clear();
    await tester.longPress(find.text('This device was revoked.'));
    await tester.tap(find.text('This device was revoked.'));
    expect(sent, [
      const LinkIntentRetry(),
      const LinkIntentDismissRepair(title: 'This device was revoked.'),
    ]);
    await show(tester, link(LinkState.repairNeeded));
    expect(notices.last, isNull);
  });

  testWidgets('a reset asks first; its failure stays until the next intent', (
    tester,
  ) async {
    await pump(tester);
    final lost = link(
      LinkState.historyLost,
      banner: linkBanner(stopped: 'lost', canReset: true),
    );
    await show(tester, lost);
    sent.clear();
    for (final answer in ['Cancel', 'Reset']) {
      await tester.tap(find.text('Reset local data'));
      await tester.pumpAndSettle();
      await tester.tap(find.text(answer));
      await tester.pumpAndSettle();
    }
    expect(sent, [const LinkIntentResetReplica()]);

    await show(tester, const LinkShownFailed(message: 'not reset'));
    await show(tester, lost);
    expect(find.text('not reset'), findsOneWidget);
    await ctrl(tester, LogicalKeyboardKey.keyR);
    await tester.pumpAndSettle();
    expect(find.text('not reset'), findsNothing);
  });
}
