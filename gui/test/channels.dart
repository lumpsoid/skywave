import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// Answers a plugin's calls on [channel] with [answer] until the test ends,
/// in place of the system; returns the calls as they come.
List<MethodCall> answerChannel(
  String channel,
  Object? Function(MethodCall call) answer,
) {
  final calls = <MethodCall>[];
  final messenger =
      TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger;
  messenger.setMockMethodCallHandler(MethodChannel(channel), (call) async {
    calls.add(call);
    return answer(call);
  });
  addTearDown(
    () => messenger.setMockMethodCallHandler(MethodChannel(channel), null),
  );
  return calls;
}
