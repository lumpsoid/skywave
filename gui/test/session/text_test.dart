import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/highlight.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

void main() {
  const mark = TextStyle(fontWeight: FontWeight.bold);

  List<(String, bool)> parts(List<InlineSpan> spans) => [
    for (final span in spans.cast<TextSpan>()) (span.text!, span.style == mark),
  ];

  test('ranges are UTF-16, so an emoji takes two units', () {
    expect(
      parts(
        highlighted('héllo 👋 x', const [
          Utf16Range(start: 1, end: 2),
          Utf16Range(start: 6, end: 8),
        ], mark),
      ),
      [('h', false), ('é', true), ('llo ', false), ('👋', true), (' x', false)],
    );
  });

  test('ranges past the end are clipped', () {
    expect(
      parts(highlighted('abc', const [Utf16Range(start: 2, end: 9)], mark)),
      [('ab', false), ('c', true)],
    );
    expect(parts(highlighted('abc', const [], mark)), [('abc', false)]);
  });
}
