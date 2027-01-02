import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/workdir/saving.dart';

import '../channels.dart';

const _desktopDialog = 'plugins.flutter.io/file_selector';
const _phoneSheet = 'flutter_file_dialog';

void main() {
  late Directory dir;
  late String source;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('skywave-saving');
    addTearDown(() => dir.deleteSync(recursive: true));
    source = '${dir.path}/aaa';
    File(source).writeAsStringSync('one');
  });

  void runOn(TargetPlatform platform) {
    debugDefaultTargetPlatformOverride = platform;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
  }

  Future<String?> save() =>
      platformSaveWorkdirFile(source: source, name: 'report.html');

  group('a desktop', () {
    setUp(() => runOn(TargetPlatform.linux));

    test('copies the file to the place picked', () async {
      final picked = '${dir.path}/picked.html';
      final asked = answerChannel(_desktopDialog, (_) => picked);
      expect(await save(), picked);
      expect(File(picked).readAsStringSync(), 'one');
      expect(asked.single.method, 'getSavePath');
      expect(
        asked.single.arguments,
        containsPair('suggestedName', 'report.html'),
      );
    });

    test('saves nothing when cancelled', () async {
      answerChannel(_desktopDialog, (_) => null);
      expect(await save(), isNull);
      expect(dir.listSync(), hasLength(1));
    });
  });

  for (final platform in [TargetPlatform.android, TargetPlatform.iOS]) {
    group('on ${platform.name}', () {
      setUp(() => runOn(platform));

      test('the save-as sheet copies the file itself', () async {
        final asked = answerChannel(_phoneSheet, (_) => '/picked/report.html');
        expect(await save(), '/picked/report.html');
        expect(asked.single.method, 'saveFile');
        expect(
          asked.single.arguments,
          allOf(
            containsPair('sourceFilePath', source),
            containsPair('fileName', 'report.html'),
          ),
        );
      });

      test('a cancelled sheet returns nothing', () async {
        answerChannel(_phoneSheet, (_) => null);
        expect(await save(), isNull);
      });
    });
  }
}
