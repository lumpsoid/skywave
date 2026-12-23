import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/session/voice.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import 'rows.dart';

import '../fakes.dart';

final _originalRecorder = makeRecorder;

TimelineHolder _holding() =>
    TimelineHolder()..apply(TimelineUpdateSnapshot(sessionId: 's1', items: []));

ComposerScreenView _draft({
  int rev = 1,
  bool microphone = true,
  ComposerTranscription? transcription,
}) => composerWith(
  rev: rev,
  microphone: microphone,
  transcription: transcription,
);

/// Records nothing: says what was asked of it.
class _FakeRecorder implements VoiceRecorder {
  _FakeRecorder({this.allowed = true});

  final bool allowed;
  final calls = <String>[];

  @override
  Future<bool> start() async {
    calls.add('start');
    return allowed;
  }

  @override
  Future<String?> stop() async {
    calls.add('stop');
    return '/tmp/recording.m4a';
  }

  @override
  Future<void> cancel() async => calls.add('cancel');

  @override
  void dispose() => calls.add('dispose');
}

void main() {
  late _FakeRecorder recorder;

  setUp(() {
    recorder = _FakeRecorder();
    makeRecorder = () => recorder;
  });

  tearDown(() {
    makeRecorder = _originalRecorder;
  });

  /// A widget test on Android, where the microphone is; the platform is
  /// put back before the framework checks it.
  void testOnAndroid(
    String description,
    Future<void> Function(WidgetTester tester) body,
  ) {
    testWidgets(description, (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      try {
        await body(tester);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }

  /// Pumps a new page until Rust's answer: a transcription's spinner never
  /// settles. Returns Rust's side, which records what the page sent.
  Future<FakeSession> pump(
    WidgetTester tester,
    ComposerScreenView draft,
  ) async {
    final session = FakeSession(composer: draft);
    await tester.pumpWidget(
      MaterialApp(
        home: SessionPage(
          key: UniqueKey(),
          channel: session.channel,
          onTop: true,
          link: silentLink(),
          screen: screenWith(),
          subagent: null,
          timeline: _holding(),
          send: (_) {},
          onSearch: () {},
          onDetails: () {},
          onWorkdir: () {},
          onCrop: (_) {},
        ),
      ),
    );
    await tester.pump();
    return session;
  }

  testOnAndroid('the microphone records, then stop sends the recording', (
    tester,
  ) async {
    final sent = await pump(tester, _draft());
    await tester.tap(find.byKey(const Key('microphone')));
    await tester.pump();
    expect(recorder.calls, ['start']);
    expect(find.text('Recording'), findsOneWidget);
    expect(find.text('0:00'), findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('0:03'), findsOneWidget);

    await tester.tap(find.byTooltip('Stop and transcribe'));
    await tester.pump();
    expect(recorder.calls, ['start', 'stop']);
    expect(sent.asked.whereType<SessionIntentTranscribe>(), [
      const SessionIntentTranscribe(
        sessionId: 's1',
        path: '/tmp/recording.m4a',
      ),
    ]);
    expect(find.text('Recording'), findsNothing);
  });

  testOnAndroid('✕ throws a recording away unsent', (tester) async {
    final sent = await pump(tester, _draft());
    await tester.tap(find.byKey(const Key('microphone')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('recording-cancel')));
    await tester.pump();
    expect(recorder.calls, ['start', 'cancel']);
    expect(sent.asked.whereType<SessionIntentTranscribe>(), isEmpty);
    expect(find.text('Recording'), findsNothing);
  });

  testOnAndroid('without the microphone allowed nothing records', (
    tester,
  ) async {
    recorder = _FakeRecorder(allowed: false);
    await pump(tester, _draft());
    await tester.tap(find.byKey(const Key('microphone')));
    await tester.pump();
    expect(find.text('Recording'), findsNothing);
    expect(
      find.text('Allow the microphone to record a message.'),
      findsOneWidget,
    );
  });

  testOnAndroid(
    'the microphone shows only where the hub and platform offer it',
    (tester) async {
      await pump(tester, _draft(microphone: false));
      expect(find.byKey(const Key('microphone')), findsNothing);

      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      await pump(tester, _draft(rev: 2));
      expect(find.byKey(const Key('microphone')), findsNothing);
      debugDefaultTargetPlatformOverride = TargetPlatform.android;

      // Control: offered on Android.
      await pump(tester, _draft(rev: 3));
      expect(find.byKey(const Key('microphone')), findsOneWidget);
    },
  );

  testOnAndroid('a transcription under way shows, and ✕ gives it up', (
    tester,
  ) async {
    final sent = await pump(
      tester,
      _draft(transcription: const ComposerTranscription()),
    );
    expect(find.text('Transcribing…'), findsOneWidget);
    expect(find.byKey(const Key('microphone')), findsNothing);
    expect(find.byKey(const Key('transcription-retry')), findsNothing);
    await tester.tap(find.byKey(const Key('transcription-end')));
    expect(sent.asked.whereType<SessionIntentEndTranscription>(), [
      const SessionIntentEndTranscription(sessionId: 's1'),
    ]);
  });

  testOnAndroid('a failed transcription says why and retries', (tester) async {
    final sent = await pump(
      tester,
      _draft(
        transcription: const ComposerTranscription(
          failure: 'the recording is too long',
        ),
      ),
    );
    expect(
      find.text('Not transcribed: the recording is too long'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('transcription-retry')));
    expect(sent.asked.whereType<SessionIntentRetryTranscription>(), [
      const SessionIntentRetryTranscription(sessionId: 's1'),
    ]);
  });
}
