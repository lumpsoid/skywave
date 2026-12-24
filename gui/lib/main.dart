import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:rinf/rinf.dart';
import 'package:skywave_gui/app.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/boot_holder.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/effects/alerts.dart';
import 'package:skywave_gui/effects/background_service.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/effects/notifications.dart';
import 'package:skywave_gui/holders.dart';
import 'package:skywave_gui/home/covered_session.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_page.dart';
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/search/search_page.dart';
import 'package:skywave_gui/session/info_page.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/settings/notifications_page.dart';
import 'package:skywave_gui/settings/server_addresses_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_page.dart';
import 'package:skywave_gui/usage/limits_page.dart';
import 'package:skywave_gui/usage/usage_page.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

/// Starts Rust, subscribes the holders, then boots the core. The GUI shows
/// the startup page until Rust answers [Booted].
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  LicenseRegistry.addLicense(_bundledFontLicense);
  await initializeRust(assignRustSignal);

  final messenger = GlobalKey<ScaffoldMessengerState>();
  late final Holders holders;
  final notifications = SystemNotifications(
    onOpenSession: (sessionId) {
      holders.routes.uncover(sessionId);
      sendToRust.act(ActionIntentOpenSession(sessionId: sessionId));
    },
  );
  // Listening before runApp: Kotlin may report the service already.
  final background = BackgroundService(sendToRust)..listen();
  final sink = AppEffectSink(messenger, notifications, background);
  holders = Holders(effects: sink)..connect();
  AlertsListener(sink).connect();
  CoveredSession(holders.routes, sendToRust);
  // Not awaited: on iOS and macOS it waits for the permission prompt.
  unawaited(notifications.init());
  final boot = BootHolder();
  unawaited(boot.connect());

  runApp(
    SkywaveApp(
      boot: boot,
      holders: holders,
      channels: PageChannels(
        approvals: ApprovalsChannel(
          shown: ApprovalsShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        crop: CropChannel(
          shown: CropShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        link: LinkChannel(
          shown: LinkShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        notifications: NotificationsChannel(
          shown: NotificationsShown.rustSignalStream.map(
            (pack) => pack.message,
          ),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        pairing: PairingChannel(
          shown: PairingShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        search: SearchChannel(
          shown: SearchShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        serverAddresses: ServerAddressesChannel(
          shown: ServerAddressesShown.rustSignalStream.map(
            (pack) => pack.message,
          ),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        session: SessionChannel(
          shown: SessionShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        sessionInfo: SessionInfoChannel(
          shown: SessionInfoShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        sessions: SessionsChannel(
          shown: SessionsShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        settings: SettingsChannel(
          shown: SettingsShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        storage: StorageChannel(
          shown: StorageShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        usage: UsageChannel(
          shown: UsageShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        usageLimits: UsageLimitsChannel(
          shown: UsageLimitsShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        workdir: WorkdirChannel(
          shown: WorkdirShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
        worktrees: WorktreesChannel(
          shown: WorktreesShown.rustSignalStream.map((pack) => pack.message),
          send: (intent) => intent.sendSignalToRust(),
          epoch: boot.epoch,
        ),
      ),
      send: sendToRust,
      messenger: messenger,
      onReattach: () => unawaited(notifications.openLaunching()),
    ),
  );
}

/// The bundled JetBrains Mono's license, which the OFL requires to ship with
/// the font; the licenses page lists it beside the packages'.
Stream<LicenseEntry> _bundledFontLicense() async* {
  yield LicenseEntryWithLineBreaks(const [
    'JetBrains Mono',
  ], await rootBundle.loadString('fonts/jetbrains_mono/OFL.txt'));
}
