import 'dart:io';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/foundation.dart' hide listEquals;
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/session/history_picker.dart';
import 'package:skywave_gui/session/image_picking.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/snippets.dart';
import 'package:skywave_gui/session/voice.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

/// Whether Enter sends (a hardware keyboard is the norm) or makes a new
/// line (a soft keyboard, with the send button).
bool get enterSends => switch (defaultTargetPlatform) {
  TargetPlatform.linux ||
  TargetPlatform.macOS ||
  TargetPlatform.windows => true,
  _ => false,
};

/// Whether images can be pasted (Ctrl+V, Cmd+V on macOS) and dropped onto
/// the composer: the desktops, where the clipboard and drop plugins apply.
bool get _desktop => switch (defaultTargetPlatform) {
  TargetPlatform.linux ||
  TargetPlatform.macOS ||
  TargetPlatform.windows => true,
  _ => false,
};

/// The composer. Its field is the user's while typing: every change of
/// text or cursor goes to Rust as `DraftEdited`, naming the `rev` the field
/// was filled at (UTF-16 cursor, as Dart strings index), and Rust's `text`
/// overwrites it only when `rev` changes (the session opened, a prompt was
/// recalled, a sent message cleared it). Whether it can be sent is Rust's
/// (`can_send`): Enter and Send always ask, and Rust sends nothing when there
/// is nothing to send.
class Composer extends StatefulWidget {
  const Composer({
    required this.sessionId,
    required this.composer,
    required this.attachments,
    required this.sendPage,
    this.focusNode,
    this.settings,
    this.hint,
    super.key,
  });

  final String sessionId;

  /// What Rust says of the composer; null before it answers, while the field
  /// takes no typing.
  final ComposerScreenView? composer;

  /// What the message carries besides its text; null before Rust answers.
  final AttachmentsView? attachments;

  /// Sends on the session page's channel: everything the composer does.
  final void Function(SessionIntent intent) sendPage;

  /// Under the field, beside the input menu: how the agent treats the
  /// message (the settings pill). Hidden in shell mode, where it does not
  /// apply.
  final Widget? settings;

  /// The field's focus, owned by the caller.
  final FocusNode? focusNode;

  /// The message field's placeholder, in place of the usual one; the
  /// shell's keeps its own.
  final String? hint;

  @override
  State<Composer> createState() => ComposerState();
}

class ComposerState extends State<Composer> {
  final _field = TextEditingController();
  late FocusNode _focus;
  bool _ownsFocus = false;
  int? _rev;
  TextEditingValue _sent = TextEditingValue.empty;

  /// The snippets as Rust sent them last, so an open picker follows edits
  /// and deletions.
  late final _snippets = ValueNotifier(_snippetsOf(widget.composer));

  static List<SnippetView> _snippetsOf(ComposerScreenView? composer) =>
      composer?.snippets ?? const [];

  VoiceRecorder? _recorder;

  /// A recording is under way.
  bool _recording = false;

  /// A start or stop of the recorder is on its way: the button waits.
  bool _recorderBusy = false;

  /// The last tap on the microphone could not record: the system refused
  /// it. Shown over the field until the next tap.
  bool _microphoneRefused = false;

  @override
  void initState() {
    super.initState();
    _adoptFocus();
    _take(widget.composer);
    _field.addListener(_edited);
  }

  void _adoptFocus() {
    if (widget.focusNode case final node?) {
      _focus = node;
    } else {
      _focus = FocusNode(debugLabel: 'composer');
      _ownsFocus = true;
    }
    _focus.onKeyEvent = _onKey;
  }

  @override
  void didUpdateWidget(Composer oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.focusNode != widget.focusNode) {
      if (_ownsFocus) _focus.dispose();
      _ownsFocus = false;
      _adoptFocus();
    }
    _take(widget.composer);
    final snippets = _snippetsOf(widget.composer);
    if (!listEquals(_snippetsOf(oldWidget.composer), snippets)) {
      // An open picker is another route: it rebuilds after this frame.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _snippets.value = snippets;
      });
    }
  }

  @override
  void dispose() {
    final recorder = _recorder;
    if (recorder != null) {
      // Leaving mid-recording throws it away.
      if (_recording) {
        recorder.cancel().whenComplete(recorder.dispose);
      } else {
        recorder.dispose();
      }
    }
    _field.dispose();
    _snippets.dispose();
    if (_ownsFocus) _focus.dispose();
    super.dispose();
  }

  /// The microphone shows: the platform records, and Rust offers it, or
  /// offers it only to stop the recording under way here.
  bool get _microphone =>
      microphoneAvailable &&
      switch (widget.composer?.microphone) {
        MicrophoneView.offered => true,
        MicrophoneView.busy => _recording,
        MicrophoneView.off || null => false,
      };

  /// Starts recording, or stops and sends the recording for its words.
  Future<void> _toggleRecording() async {
    if (_recorderBusy) return;
    setState(() {
      _recorderBusy = true;
      _microphoneRefused = false;
    });
    try {
      if (!_recording) {
        final recorder = _recorder ??= makeRecorder();
        final started = await recorder.start();
        if (!mounted) return;
        if (!started) {
          setState(() => _microphoneRefused = true);
          return;
        }
        setState(() => _recording = true);
      } else {
        final path = await _recorder!.stop();
        if (!mounted) return;
        setState(() => _recording = false);
        if (path != null) {
          widget.sendPage(
            SessionIntentTranscribe(sessionId: widget.sessionId, path: path),
          );
        }
      }
    } finally {
      if (mounted) setState(() => _recorderBusy = false);
    }
  }

  /// Throws the recording under way away.
  Future<void> _cancelRecording() async {
    if (_recorderBusy || !_recording) return;
    setState(() => _recorderBusy = true);
    try {
      await _recorder!.cancel();
    } finally {
      if (mounted) {
        setState(() {
          _recording = false;
          _recorderBusy = false;
        });
      }
    }
  }

  /// Takes Rust's text when its revision is new; otherwise the field stays
  /// the user's.
  void _take(ComposerScreenView? composer) {
    if (composer == null || composer.rev == _rev) return;
    _rev = composer.rev;
    final value = TextEditingValue(
      text: composer.text,
      selection: TextSelection.collapsed(
        offset: composer.cursorUtf16.clamp(0, composer.text.length),
      ),
    );
    // Not an edit of the user's: no DraftEdited for it.
    _sent = value;
    _field.value = value;
  }

  void _edited() {
    final value = _field.value;
    if (value.text == _sent.text &&
        value.selection.extentOffset == _sent.selection.extentOffset) {
      return;
    }
    final rev = _rev;
    // Before Rust's first answer the field is read-only: nothing to name.
    if (rev == null) return;
    _sent = value;
    final cursor = value.selection.isValid
        ? value.selection.extentOffset.clamp(0, value.text.length)
        : value.text.length;
    widget.sendPage(
      SessionIntentDraftEdited(
        sessionId: widget.sessionId,
        rev: rev,
        text: value.text,
        cursorUtf16: cursor,
      ),
    );
  }

  bool get _shell => widget.composer?.mode == ComposerModeView.shell;

  /// Asks Rust to send what the field holds, as filled at its `rev`: Rust
  /// sends nothing when there is nothing to send or it must wait. The edits
  /// typed before it went first on the same channel.
  void submit() {
    final rev = _rev;
    if (rev == null) return;
    widget.sendPage(SessionIntentSend(sessionId: widget.sessionId, rev: rev));
  }

  void _recall({required bool older}) => widget.sendPage(
    SessionIntentRecall(sessionId: widget.sessionId, older: older),
  );

  void _openHistorySearch() => widget.sendPage(
    SessionIntentOpenHistorySearch(sessionId: widget.sessionId),
  );

  void _closeHistorySearch() => widget.sendPage(
    SessionIntentCloseHistorySearch(sessionId: widget.sessionId),
  );

  void _moveHistorySearch({required bool older}) => widget.sendPage(
    SessionIntentMoveHistorySearch(sessionId: widget.sessionId, older: older),
  );

  /// Puts a picker row's command in the field: `row` a tapped one, null the
  /// selected one.
  void _acceptHistorySearch(int? row) => widget.sendPage(
    SessionIntentAcceptHistorySearch(sessionId: widget.sessionId, row: row),
  );

  /// Picks files and attaches each one to the draft, in the order picked.
  Future<void> _attach() async {
    final paths = await pickAttachments(context);
    if (!mounted) return;
    _attachFiles(paths);
  }

  /// Attaches the files to the draft, in order. An image is attached as an
  /// image; any other file is attached as a file, written into the workdir
  /// when the message is sent.
  void _attachFiles(List<String> paths) {
    if (paths.isEmpty) return;
    widget.sendPage(
      SessionIntentAttachFiles(sessionId: widget.sessionId, paths: paths),
    );
  }

  void _attachImage(Uint8List bytes) => widget.sendPage(
    SessionIntentAttachImageBytes(
      sessionId: widget.sessionId,
      image: PastedImage(bytes: bytes),
    ),
  );

  /// Ctrl+V (Cmd+V on macOS): an image on the clipboard is attached, and
  /// anything else is pasted as text, as the field would paste it.
  Future<void> _paste() async {
    final image = await readClipboardImage();
    if (!mounted) return;
    if (image != null) {
      _attachImage(image);
      return;
    }
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    if (!mounted || text == null) return;
    final selection = _field.selection.isValid
        ? _field.selection
        : TextSelection.collapsed(offset: _field.text.length);
    _field.value = _field.value.replaced(selection, text);
  }

  /// Content the phone keyboard inserts (a GIF from the keyboard's
  /// picker, say): attached when it came with its bytes. The mime types
  /// are limited to images by the configuration.
  void _contentInserted(KeyboardInsertedContent content) {
    final data = content.data;
    if (data != null) _attachImage(data);
  }

  /// Opens the snippets (in shell mode the saved commands); one put in
  /// brings the focus back to the field.
  Future<void> _pickSnippet() => pickSnippet(
    context,
    sessionId: widget.sessionId,
    snippets: _snippets,
    canSave: widget.composer?.canSaveSnippet ?? false,
    shell: _shell,
    send: widget.sendPage,
    onInserted: _focus.requestFocus,
  );

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final keyboard = HardwareKeyboard.instance;
    final key = event.logicalKey;
    final ctrl = keyboard.isControlPressed || keyboard.isMetaPressed;
    final composing =
        _field.value.composing.isValid && !_field.value.composing.isCollapsed;
    if (composing) return KeyEventResult.ignored;

    final picking = _shell && widget.composer?.historySearch != null;
    if (ctrl && key == LogicalKeyboardKey.keyR && _shell) {
      // Toggles on the key down only: a held key's repeats would flicker it
      // open and closed. The repeats are still handled, so no R is typed.
      if (event is KeyDownEvent) {
        picking ? _closeHistorySearch() : _openHistorySearch();
      }
      return KeyEventResult.handled;
    }
    if (picking) {
      final VoidCallback? action = switch (key) {
        LogicalKeyboardKey.enter ||
        LogicalKeyboardKey.numpadEnter ||
        LogicalKeyboardKey.tab => () => _acceptHistorySearch(null),
        LogicalKeyboardKey.escape => _closeHistorySearch,
        LogicalKeyboardKey.arrowUp => () => _moveHistorySearch(older: true),
        LogicalKeyboardKey.arrowDown => () => _moveHistorySearch(older: false),
        _ when ctrl && key == LogicalKeyboardKey.keyP =>
          () => _moveHistorySearch(older: true),
        _ when ctrl && key == LogicalKeyboardKey.keyN =>
          () => _moveHistorySearch(older: false),
        _ => null,
      };
      if (action != null) {
        action();
        return KeyEventResult.handled;
      }
    }

    final paste = defaultTargetPlatform == TargetPlatform.macOS
        ? keyboard.isMetaPressed
        : keyboard.isControlPressed;
    if (paste && key == LogicalKeyboardKey.keyV && _desktop && !_shell) {
      // Handled here so the field's own paste does not run as well. Only
      // the key down pastes: a held key repeats without pasting again.
      if (event is KeyDownEvent) _paste();
      return KeyEventResult.handled;
    }

    if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.numpadEnter) {
      if (!enterSends || keyboard.isShiftPressed) return KeyEventResult.ignored;
      // Blank or not, Enter is the send key here: no stray new line.
      submit();
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.keyP) {
      _recall(older: true);
      return KeyEventResult.handled;
    }
    if (ctrl && key == LogicalKeyboardKey.keyN) {
      _recall(older: false);
      return KeyEventResult.handled;
    }
    final text = _field.text;
    final cursor = _field.selection.extentOffset.clamp(0, text.length);
    if (key == LogicalKeyboardKey.arrowUp &&
        !text.substring(0, cursor).contains('\n')) {
      _recall(older: true);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowDown &&
        !text.substring(cursor).contains('\n')) {
      _recall(older: false);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final composer = widget.composer;
    final shell = _shell;
    // None in shell mode: Rust sends none there, in the same answer.
    final attachments = widget.attachments;
    final notes = [?composer?.toLabel, ?composer?.historyLabel];
    final settings = shell ? null : widget.settings;
    // One line height in both modes, whatever the font's own metrics: mono
    // runs taller, and the field (with the row under it) would move on a
    // switch. Its hint takes it too: an empty field is the hint's height.
    final fieldStyle = theme.textTheme.bodyLarge!.copyWith(
      height: 1.5,
      fontFamily: shell ? monoFamily : null,
      fontFamilyFallback: shell ? monoFallback : null,
    );
    final body = Material(
      color: theme.colorScheme.surfaceContainer,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(8, 6, 8, 6),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (composer?.historySearch case final search? when shell)
                HistoryPicker(view: search, onPick: _acceptHistorySearch),
              if (composer?.unsavedNote case final note?)
                FailureNote(message: note),
              if (_microphoneRefused)
                const FailureNote(
                  message: 'Allow the microphone to record a message.',
                ),
              if (composer?.sendNote case final note?)
                Padding(
                  key: const Key('send-note'),
                  padding: const EdgeInsets.only(left: 4, bottom: 4),
                  child: Text(
                    note,
                    style: theme.textTheme.labelSmall?.copyWith(
                      color: colors.muted,
                    ),
                  ),
                ),
              if (notes.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(left: 4, bottom: 4),
                  child: Row(
                    children: [
                      Icon(
                        composer?.historyLabel != null
                            ? Icons.history
                            : Icons.call_made,
                        size: 14,
                        color: colors.muted,
                      ),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          notes.join(' · '),
                          style: theme.textTheme.labelSmall?.copyWith(
                            color: colors.muted,
                          ),
                        ),
                      ),
                      if (composer?.historyLabel != null) ...[
                        IconButton(
                          key: const Key('history-older-step'),
                          tooltip: 'Older prompt',
                          visualDensity: VisualDensity.compact,
                          iconSize: 18,
                          onPressed: () => _recall(older: true),
                          icon: const Icon(Icons.keyboard_arrow_up),
                        ),
                        IconButton(
                          key: const Key('history-newer-step'),
                          tooltip: 'Newer prompt',
                          visualDensity: VisualDensity.compact,
                          iconSize: 18,
                          onPressed: () => _recall(older: false),
                          icon: const Icon(Icons.keyboard_arrow_down),
                        ),
                      ],
                    ],
                  ),
                ),
              if (attachments != null) ...[
                if (attachments.refusals.isNotEmpty)
                  _Refusals(refusals: attachments.refusals),
                if (attachments.images.isNotEmpty || attachments.preparing > 0)
                  _ImageChips(
                    sessionId: widget.sessionId,
                    images: attachments.images,
                    preparing: attachments.preparing,
                    send: widget.sendPage,
                  ),
                if (attachments.files.isNotEmpty)
                  _FileChips(
                    sessionId: widget.sessionId,
                    files: attachments.files,
                    send: widget.sendPage,
                  ),
              ],
              if (_recording)
                RecordingBar(onCancel: _cancelRecording)
              else if (composer?.transcription case final transcription?)
                TranscriptionBar(
                  sessionId: widget.sessionId,
                  transcription: transcription,
                  send: widget.sendPage,
                ),
              // The field, and under it the input menu, the settings pill
              // and the buttons, in one box.
              DecoratedBox(
                key: const Key('composer-box'),
                decoration: BoxDecoration(
                  color: theme.colorScheme.surfaceContainerHigh,
                  borderRadius: BorderRadius.circular(18),
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _Prompted(
                      prompt: shell
                          ? _ShellPrompt(
                              prompt: composer?.prompt,
                              style: fieldStyle,
                              onCondition: () => widget.sendPage(
                                SessionIntentCycleCondition(
                                  sessionId: widget.sessionId,
                                ),
                              ),
                            )
                          : null,
                      // Its scrolling stays in the field: it must not tint
                      // the app bar, as the panels' scrolling doesn't.
                      field: NotificationListener<ScrollNotification>(
                        onNotification: (_) => true,
                        child: NotificationListener<ScrollMetricsNotification>(
                          onNotification: (_) => true,
                          child: TextField(
                            controller: _field,
                            focusNode: _focus,
                            // Typing waits for Rust's first answer: an edit
                            // must name the field's `rev`.
                            readOnly: composer == null,
                            minLines: 1,
                            maxLines: 8,
                            keyboardType: TextInputType.multiline,
                            textInputAction: TextInputAction.newline,
                            textCapitalization: shell
                                ? TextCapitalization.none
                                : TextCapitalization.sentences,
                            autocorrect: !shell,
                            enableSuggestions: !shell,
                            // The phone keyboard's images (agent mode only).
                            contentInsertionConfiguration: shell
                                ? null
                                : ContentInsertionConfiguration(
                                    allowedMimeTypes: const [
                                      'image/png',
                                      'image/jpeg',
                                      'image/gif',
                                      'image/webp',
                                    ],
                                    onContentInserted: _contentInserted,
                                  ),
                            style: fieldStyle,
                            strutStyle: StrutStyle.fromTextStyle(
                              fieldStyle,
                              forceStrutHeight: true,
                            ),
                            decoration: InputDecoration(
                              hintText: shell
                                  ? 'command'
                                  : widget.hint ?? 'Message the agent',
                              hintStyle: fieldStyle.copyWith(
                                color: theme.colorScheme.onSurfaceVariant,
                              ),
                              isDense: true,
                              // The shell's prompt holds the left edge.
                              contentPadding: EdgeInsets.fromLTRB(
                                shell ? 8 : 16,
                                10,
                                16,
                                6,
                              ),
                              border: InputBorder.none,
                            ),
                          ),
                        ),
                      ),
                    ),
                    Row(
                      children: [
                        _InputMenu(
                          actions: [
                            _InputAction(
                              key: const Key('composer-snippets'),
                              icon: Icons.bookmark_outline,
                              title: shell ? 'Saved commands' : 'Snippets',
                              onTap: () => _pickSnippet(),
                            ),
                            if (!shell)
                              _InputAction(
                                key: const Key('attach-file'),
                                icon: Icons.attach_file,
                                title: 'Attach file',
                                onTap: () => _attach(),
                              ),
                            _InputAction(
                              key: const Key('history-older'),
                              icon: Icons.history,
                              title: 'Previous prompt',
                              onTap: () => _recall(older: true),
                            ),
                            if (shell)
                              _InputAction(
                                key: const Key('history-search'),
                                icon: Icons.manage_search,
                                title: 'Search history',
                                onTap: _openHistorySearch,
                              ),
                          ],
                        ),
                        Expanded(
                          child: Align(
                            alignment: AlignmentDirectional.centerStart,
                            child: settings,
                          ),
                        ),
                        if (_microphone)
                          IconButton(
                            key: const Key('microphone'),
                            tooltip: !_recording
                                ? 'Record a message'
                                : 'Stop and transcribe',
                            onPressed: _recorderBusy ? null : _toggleRecording,
                            icon: !_recording
                                ? const Icon(Icons.mic_none)
                                : Icon(
                                    Icons.stop,
                                    color: theme.colorScheme.error,
                                  ),
                          ),
                        IconButton.filled(
                          key: const Key('composer-send'),
                          tooltip: shell ? 'Run' : 'Send',
                          onPressed: (composer?.canSend ?? false)
                              ? submit
                              : null,
                          icon: const Icon(Icons.arrow_upward),
                        ),
                        const SizedBox(width: 4),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
    // Files dropped on a desktop window; off in shell mode.
    if (!_desktop) return body;
    return DropTarget(
      enable: !shell,
      onDragDone: (details) =>
          _attachFiles([for (final file in details.files) file.path]),
      child: body,
    );
  }
}

/// Above the field: why what was picked or pasted last was not attached. Many
/// scroll, so they never push the field away.
class _Refusals extends StatelessWidget {
  const _Refusals({required this.refusals});

  final List<String> refusals;

  @override
  Widget build(BuildContext context) {
    // Its scrolling must not tint the app bar, as the field's.
    return NotificationListener<ScrollNotification>(
      onNotification: (_) => true,
      child: NotificationListener<ScrollMetricsNotification>(
        onNotification: (_) => true,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxHeight: 120),
          child: SingleChildScrollView(
            child: Column(
              children: [
                for (final refusal in refusals) FailureNote(message: refusal),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Above the field: the draft's images, each with a ✕, and a spinner for
/// each one still being prepared.
class _ImageChips extends StatelessWidget {
  const _ImageChips({
    required this.sessionId,
    required this.images,
    required this.preparing,
    required this.send,
  });

  final String sessionId;
  final List<ComposerImage> images;
  final int preparing;
  final void Function(SessionIntent intent) send;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 64,
      child: ListView(
        scrollDirection: Axis.horizontal,
        // Room above and below the thumbnails for the ✕ that overhangs.
        padding: const EdgeInsets.fromLTRB(4, 6, 4, 2),
        children: [
          for (final image in images)
            Padding(
              padding: const EdgeInsets.only(right: 8),
              child: _ImageChip(
                image: image,
                onDetach: () => send(
                  SessionIntentDetachImage(
                    sessionId: sessionId,
                    sha256: image.sha256,
                  ),
                ),
              ),
            ),
          for (var i = 0; i < preparing; i++)
            Padding(
              padding: const EdgeInsets.only(right: 8),
              child: SizedBox(
                key: ValueKey('image-preparing-$i'),
                width: 56,
                height: 56,
                child: const Center(
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Above the field: the draft's files, each a chip with a ✕ that takes it
/// off the draft. A file that replaces one in the workdir says so.
class _FileChips extends StatelessWidget {
  const _FileChips({
    required this.sessionId,
    required this.files,
    required this.send,
  });

  final String sessionId;
  final List<ComposerFile> files;
  final void Function(SessionIntent intent) send;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(4, 4, 4, 2),
      child: Wrap(
        spacing: 6,
        runSpacing: 6,
        children: [
          for (final file in files)
            InputChip(
              key: Key('file-chip-${file.name}'),
              avatar: const Icon(Icons.insert_drive_file_outlined),
              label: Text(
                '${file.name} · ${file.sizeLabel}'
                '${file.replaces ? ' · replaces' : ''}',
              ),
              deleteIcon: const Icon(Icons.close),
              deleteButtonTooltipMessage: 'Remove file',
              onDeleted: () => send(
                SessionIntentDetachFile(sessionId: sessionId, name: file.name),
              ),
            ),
        ],
      ),
    );
  }
}

/// One image of the draft: its thumbnail, or its size where the file
/// cannot be shown, and a ✕ that takes it off the draft.
class _ImageChip extends StatelessWidget {
  const _ImageChip({required this.image, required this.onDetach});

  final ComposerImage image;
  final VoidCallback onDetach;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return Stack(
      clipBehavior: Clip.none,
      children: [
        ClipRRect(
          borderRadius: BorderRadius.circular(8),
          child: Image.file(
            File(image.path),
            width: 56,
            height: 56,
            fit: BoxFit.cover,
            cacheWidth: 112,
            errorBuilder: (context, error, stackTrace) => Container(
              width: 56,
              height: 56,
              color: theme.colorScheme.surfaceContainerHighest,
              padding: const EdgeInsets.all(2),
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  const Icon(Icons.image_outlined, size: 18),
                  Text(
                    image.sizeLabel,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.labelSmall?.copyWith(
                      color: colors.muted,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
        Positioned(
          top: -6,
          right: -6,
          child: Material(
            color: theme.colorScheme.surfaceContainerHighest,
            shape: const CircleBorder(),
            child: IconButton(
              key: Key('detach-${image.sha256}'),
              tooltip: 'Remove image',
              onPressed: onDetach,
              padding: EdgeInsets.zero,
              constraints: const BoxConstraints.tightFor(width: 24, height: 24),
              iconSize: 14,
              icon: const Icon(Icons.close),
            ),
          ),
        ),
      ],
    );
  }
}

/// The field, with [prompt] (when there is one) before its text on its
/// first line, inside the same box: on the text's baseline, so the two
/// read as one line whatever their fonts. The prompt takes at most 60% of
/// the width, so the text always has room on a phone.
class _Prompted extends StatelessWidget {
  const _Prompted({required this.prompt, required this.field});

  final Widget? prompt;
  final Widget field;

  @override
  Widget build(BuildContext context) {
    final prompt = this.prompt;
    if (prompt == null) return field;
    return LayoutBuilder(
      builder: (context, constraints) => Row(
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          ConstrainedBox(
            constraints: BoxConstraints(maxWidth: constraints.maxWidth * 0.6),
            child: prompt,
          ),
          Expanded(child: field),
        ],
      ),
    );
  }
}

/// The shell's prompt at the start of the field, in the hub's order: the
/// cwd, the condition chip, the sigil (`work [if ok ✓] $`). The chip steps
/// always → if ok → if failed, and resets after each run sent. A long cwd
/// ellipsizes. No stop here: each run in the Shell tab has its own, and
/// Ctrl+X stops the shell.
class _ShellPrompt extends StatelessWidget {
  const _ShellPrompt({
    required this.prompt,
    required this.style,
    required this.onCondition,
  });

  final ShellPromptView? prompt;

  /// The field's text style, so the prompt reads as its first line.
  final TextStyle style;
  final VoidCallback onCondition;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final prompt = this.prompt;
    final mono = style;
    return Padding(
      key: const Key('shell-prompt'),
      padding: const EdgeInsets.only(left: 16),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.baseline,
        textBaseline: TextBaseline.alphabetic,
        children: [
          if (prompt?.cwd case final cwd?) ...[
            Flexible(
              child: Text(
                cwd,
                key: const Key('shell-cwd'),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: mono,
              ),
            ),
            const SizedBox(width: 8),
          ],
          Tooltip(
            message:
                'When it runs: always, if the last run succeeded, or '
                'if it failed',
            child: InkWell(
              key: const Key('shell-condition'),
              onTap: onCondition,
              borderRadius: BorderRadius.circular(6),
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 6),
                decoration: BoxDecoration(
                  border: Border.all(color: theme.colorScheme.outlineVariant),
                  borderRadius: BorderRadius.circular(6),
                ),
                child: Text(
                  prompt?.whenLabel ?? 'always',
                  style: mono.copyWith(
                    fontSize: theme.textTheme.labelMedium?.fontSize,
                    height: 1.4,
                    color: colors.muted,
                  ),
                ),
              ),
            ),
          ),
          if (prompt != null) ...[
            const SizedBox(width: 8),
            Text(
              prompt.sigil,
              key: const Key('shell-sigil'),
              style: mono.copyWith(color: colors.muted),
            ),
          ],
        ],
      ),
    );
  }
}

/// One entry of the input menu: its key (for tests), icon, title and what
/// it does.
class _InputAction {
  const _InputAction({
    required this.key,
    required this.icon,
    required this.title,
    required this.onTap,
  });

  final Key key;
  final IconData icon;
  final String title;
  final VoidCallback onTap;
}

/// The composer's input actions behind one button: a sheet on a phone (no
/// hardware keyboard, so no key for the history), a popup on a wide window.
class _InputMenu extends StatelessWidget {
  const _InputMenu({required this.actions});

  final List<_InputAction> actions;

  @override
  Widget build(BuildContext context) {
    if (isCompact(context)) {
      return IconButton(
        key: const Key('composer-menu'),
        tooltip: 'Input actions',
        icon: const Icon(Icons.add_circle_outline),
        onPressed: () => _showSheet(context),
      );
    }
    return PopupMenuButton<VoidCallback>(
      key: const Key('composer-menu'),
      tooltip: 'Input actions',
      icon: const Icon(Icons.add_circle_outline),
      onSelected: (action) => action(),
      itemBuilder: (context) => [
        for (final a in actions)
          PopupMenuItem(
            key: a.key,
            value: a.onTap,
            child: ListTile(
              leading: Icon(a.icon),
              title: Text(a.title),
              contentPadding: EdgeInsets.zero,
            ),
          ),
      ],
    );
  }

  /// The actions as a sheet; one tapped closes the sheet, then runs.
  void _showSheet(BuildContext context) {
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      builder: (sheet) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final a in actions)
              ListTile(
                key: a.key,
                leading: Icon(a.icon),
                title: Text(a.title),
                onTap: () {
                  Navigator.of(sheet).pop();
                  a.onTap();
                },
              ),
          ],
        ),
      ),
    );
  }
}
