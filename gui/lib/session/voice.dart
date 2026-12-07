import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';
import 'package:record/record.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Whether this platform records for the composer (D69): Android only for
/// now.
bool get microphoneAvailable => defaultTargetPlatform == TargetPlatform.android;

/// Records the composer's voice message into a file the hub then hands to
/// the core, which sends it to the server for its words.
abstract class VoiceRecorder {
  /// Starts recording; false when the microphone is not allowed.
  Future<bool> start();

  /// Stops, and gives the file recorded; null when nothing was.
  Future<String?> stop();

  /// Stops and throws the recording away.
  Future<void> cancel();

  void dispose();
}

/// Makes the composer's recorder, on first use; tests replace it.
VoiceRecorder Function() makeRecorder = DeviceRecorder.new;

/// The device's microphone: AAC in an M4A file, mono at 16 kHz and
/// 32 kbit/s, about 240 KB a minute. Every transcription provider takes
/// it, and speech needs no more.
class DeviceRecorder implements VoiceRecorder {
  final _recorder = AudioRecorder();

  @override
  Future<bool> start() async {
    if (!await _recorder.hasPermission()) return false;
    final dir = await getTemporaryDirectory();
    final path =
        '${dir.path}/recording-${DateTime.now().millisecondsSinceEpoch}.m4a';
    await _recorder.start(
      const RecordConfig(
        encoder: AudioEncoder.aacLc,
        bitRate: 32000,
        sampleRate: 16000,
        numChannels: 1,
      ),
      path: path,
    );
    return true;
  }

  @override
  Future<String?> stop() => _recorder.stop();

  @override
  Future<void> cancel() => _recorder.cancel();

  @override
  void dispose() => _recorder.dispose();
}

/// Above the field while recording: how long it has run, and ✕ to throw
/// it away. The microphone button stops it and sends it.
class RecordingBar extends StatelessWidget {
  const RecordingBar({required this.onCancel, super.key});

  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(left: 12, bottom: 4),
      child: Row(
        children: [
          Icon(
            Icons.fiber_manual_record,
            size: 14,
            color: theme.colorScheme.error,
          ),
          const SizedBox(width: 8),
          Text('Recording', style: theme.textTheme.labelLarge),
          const SizedBox(width: 8),
          const _Elapsed(),
          const Spacer(),
          IconButton(
            key: const Key('recording-cancel'),
            tooltip: 'Discard the recording',
            onPressed: onCancel,
            icon: const Icon(Icons.close),
          ),
        ],
      ),
    );
  }
}

/// `m:ss` since it showed, once a second: a finer count reads no better.
/// The bar shows for the whole recording, so its ticks count its length.
class _Elapsed extends StatefulWidget {
  const _Elapsed();

  @override
  State<_Elapsed> createState() => _ElapsedState();
}

class _ElapsedState extends State<_Elapsed> {
  late final Timer _tick;
  int _seconds = 0;

  @override
  void initState() {
    super.initState();
    _tick = Timer.periodic(
      const Duration(seconds: 1),
      (_) => setState(() => _seconds++),
    );
  }

  @override
  void dispose() {
    _tick.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final text =
        '${_seconds ~/ 60}:${(_seconds % 60).toString().padLeft(2, '0')}';
    return Text(
      text,
      key: const Key('recording-elapsed'),
      style: Theme.of(context).textTheme.labelLarge
          ?.copyWith(fontFeatures: const [FontFeature.tabularFigures()]),
    );
  }
}

/// Above the field while the recording becomes text, or when that failed:
/// a spinner, or why with Retry; ✕ gives it up either way.
class TranscriptionBar extends StatelessWidget {
  const TranscriptionBar({
    required this.sessionId,
    required this.transcription,
    required this.send,
    super.key,
  });

  final String sessionId;
  final ComposerTranscription transcription;
  final SendIntent send;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final failure = transcription.failure;
    return Padding(
      padding: const EdgeInsets.only(left: 12, bottom: 4),
      child: Row(
        children: [
          if (failure == null)
            const SizedBox.square(
              dimension: 14,
              child: CircularProgressIndicator(strokeWidth: 2),
            )
          else
            Icon(Icons.error_outline, size: 16, color: theme.colorScheme.error),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              failure == null ? 'Transcribing…' : 'Not transcribed: $failure',
              key: const Key('transcription-status'),
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelLarge,
            ),
          ),
          if (failure != null)
            TextButton(
              key: const Key('transcription-retry'),
              onPressed: () =>
                  send(GuiIntentRetryTranscription(sessionId: sessionId)),
              child: const Text('Retry'),
            ),
          IconButton(
            key: const Key('transcription-end'),
            tooltip: failure == null
                ? 'Stop transcribing'
                : 'Discard the recording',
            onPressed: () =>
                send(GuiIntentEndTranscription(sessionId: sessionId)),
            icon: const Icon(Icons.close),
          ),
        ],
      ),
    );
  }
}
