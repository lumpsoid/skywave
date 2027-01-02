import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:open_filex/open_filex.dart';
import 'package:skywave_gui/workdir/opening.dart';

import '../channels.dart';

/// The system's opener: keeps what it was handed and answers [result].
class _System {
  OpenResult result = OpenResult();
  final opened = <({String path, String? type, String? uti})>[];

  Future<OpenResult> open(String path, {String? type, String? uti}) async {
    opened.add((path: path, type: type, uti: uti));
    return result;
  }
}

void main() {
  late Directory dir;
  late _System system;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('skywave-opening');
    addTearDown(() => dir.deleteSync(recursive: true));
    system = _System();
    answerChannel(
      'plugins.flutter.io/path_provider',
      (_) => '${dir.path}/temp',
    );
  });

  /// A blob as the replica keeps it: named by its hash, without an extension.
  String blob(String hash, String content) {
    final file = File('${dir.path}/blobs/$hash')..createSync(recursive: true);
    file.writeAsStringSync(content);
    return file.path;
  }

  test('the system is handed a copy under the workdir name', () async {
    final source = blob('aaa', 'one');
    await platformOpenWorkdirFile(
      source: source,
      name: 'report.html',
      open: system.open,
    );
    final path = system.opened.single.path;
    expect(path, endsWith('/report.html'));
    expect(path, startsWith('${dir.path}/temp/'));
    expect(File(path).readAsStringSync(), 'one');
    expect(File(source).readAsStringSync(), 'one');
  });

  test('two files of one name do not overwrite each other', () async {
    for (final source in [blob('aaa', 'one'), blob('bbb', 'two')]) {
      await platformOpenWorkdirFile(
        source: source,
        name: 'report.html',
        open: system.open,
      );
    }
    expect(
      [for (final file in system.opened) File(file.path).readAsStringSync()],
      ['one', 'two'],
    );
  });

  test('a file opens a second time', () async {
    final source = blob('aaa', 'one');
    for (var time = 0; time < 2; time++) {
      await platformOpenWorkdirFile(
        source: source,
        name: 'report.html',
        open: system.open,
      );
    }
    expect(system.opened, hasLength(2));
  });

  test('text is handed over as it lies, and named text', () async {
    final source = blob('aaa', 'one');
    await platformOpenTextFile(source, open: system.open);
    expect(system.opened, [
      (path: source, type: 'text/plain', uti: 'public.plain-text'),
    ]);
  });

  test('a refusal from the system throws its reason', () async {
    system.result = OpenResult(
      type: ResultType.noAppToOpen,
      message: 'No APP found to open this file.',
    );
    final refused = throwsA(
      isA<Exception>().having(
        (error) => '$error',
        'reason',
        contains('No APP found to open this file.'),
      ),
    );
    final source = blob('aaa', 'one');
    await expectLater(
      platformOpenWorkdirFile(
        source: source,
        name: 'report.html',
        open: system.open,
      ),
      refused,
    );
    await expectLater(
      platformOpenTextFile(source, open: system.open),
      refused,
    );
  });
}
