import 'dart:io';

import 'package:open_filex/open_filex.dart';
import 'package:path_provider/path_provider.dart';

/// Hands the file at [path] to the system. Tests replace it: on a desktop the
/// real one starts a program.
typedef SystemOpen = Future<OpenResult> Function(
  String path, {
  String? type,
  String? uti,
});

/// Opens a downloaded file, at [source] on this device, with the system's
/// default handler for a file named [name]; throws with the reason when the
/// system cannot open it.
typedef OpenWorkdirFile = Future<void> Function({
  required String source,
  required String name,
});

/// A blob is stored without an extension, and the system picks a handler by
/// the file's name, so the blob is copied under its workdir name first: an
/// `.html` file then opens in the browser, a `.pdf` in the PDF viewer. The
/// copy sits in a directory named after the blob, so two files of one name
/// never overwrite each other, and the system clears the temporary directory.
Future<void> platformOpenWorkdirFile({
  required String source,
  required String name,
  SystemOpen open = OpenFilex.open,
}) async {
  final temp = await getTemporaryDirectory();
  final blob = source.split(Platform.pathSeparator).last;
  final dir = await Directory('${temp.path}/open/$blob')
      .create(recursive: true);
  final copy = await File(source).copy('${dir.path}/$name');
  final result = await open(copy.path);
  if (result.type != ResultType.done) {
    throw Exception(result.message);
  }
}

/// Opens the downloaded file at [source] on this device as plain text; throws
/// with the reason when the system cannot open it.
typedef OpenTextFile = Future<void> Function(String source);

/// The system's text viewer. A blob has no extension, so Android and iOS are
/// told that it is text.
Future<void> platformOpenTextFile(
  String source, {
  SystemOpen open = OpenFilex.open,
}) async {
  final result = await open(
    source,
    type: 'text/plain',
    uti: 'public.plain-text',
  );
  if (result.type != ResultType.done) {
    throw Exception(result.message);
  }
}
