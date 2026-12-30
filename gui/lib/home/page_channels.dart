import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/crop/crop_page.dart';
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

/// Every page's channel with Rust, one field each, built once in `main`.
class PageChannels {
  const PageChannels({
    required this.approvals,
    required this.crop,
    required this.link,
    required this.notifications,
    required this.pairing,
    required this.search,
    required this.serverAddresses,
    required this.session,
    required this.sessionInfo,
    required this.sessions,
    required this.settings,
    required this.storage,
    required this.timeline,
    required this.usage,
    required this.usageLimits,
    required this.workdir,
    required this.workdirText,
    required this.worktrees,
  });

  final ApprovalsChannel approvals;
  final CropChannel crop;
  final LinkChannel link;
  final NotificationsChannel notifications;
  final PairingChannel pairing;
  final SearchChannel search;
  final ServerAddressesChannel serverAddresses;
  final SessionChannel session;
  final SessionInfoChannel sessionInfo;
  final SessionsChannel sessions;
  final SettingsChannel settings;
  final StorageChannel storage;

  /// The session page's second way out: its timeline's rows and search, as
  /// changes (D72). Its intents go on [session].
  final Stream<TimelineShown> timeline;
  final UsageChannel usage;
  final UsageLimitsChannel usageLimits;
  final WorkdirChannel workdir;

  /// The workdir page's second way out: the text of the diff or file it shows
  /// (D72).
  final Stream<WorkdirTextShown> workdirText;
  final WorktreesChannel worktrees;
}
