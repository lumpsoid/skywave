import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/shell_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Opens a run's whole output over the session: Rust sends it in the run's
/// row while it is expanded (`ExpandShellRun`, which downloads the output
/// if needed), and stops once the view closes (`CollapseShellRun`).
Future<void> showShellOutput(
  BuildContext context, {
  required String sessionId,
  required String runKey,
  required ShellHolder shell,
  required AppBarLink link,
  required SendIntent send,
  required void Function(BlobTargetView target) onCrop,
}) async {
  send(GuiIntentExpandShellRun(sessionId: sessionId, runId: runKey));
  await showDialog<void>(
    context: context,
    builder: (_) => Dialog.fullscreen(
      child: ShellOutputView(
        sessionId: sessionId,
        runKey: runKey,
        shell: shell,
        link: link,
        send: send,
        onCrop: onCrop,
      ),
    ),
  );
  send(GuiIntentCollapseShellRun(sessionId: sessionId, runId: runKey));
}

/// One run's whole output, ANSI stripped, as its row carries it: line by
/// line, selectable, with a copy of all of it and its delete and crop
/// menu. While the output is still downloading, where that stands and its
/// Download button.
class ShellOutputView extends StatelessWidget {
  const ShellOutputView({
    required this.link,
    required this.sessionId,
    required this.runKey,
    required this.shell,
    required this.send,
    required this.onCrop,
    super.key,
  });

  final AppBarLink link;

  final String sessionId;
  final String runKey;
  final ShellHolder shell;
  final SendIntent send;

  /// Opens the crop page on an output.
  final void Function(BlobTargetView target) onCrop;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: shell,
      builder: (context, _) {
        final run = shell.runs.where((run) => run.key == runKey).firstOrNull;
        return Scaffold(
          appBar: AppBar(
            leading: const CloseButton(),
            toolbarHeight: LinkTitle.toolbarHeight(context),
            flexibleSpace: LinkProgress(link: link),
            title: LinkTitle(
              title: Text(
                run?.command.split('\n').first ?? 'Shell output',
                style: const TextStyle(
                  fontFamily: monoFamily,
                  fontFamilyFallback: monoFallback,
                ),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
              link: link,
            ),
            actions: [
              IconButton(
                key: const Key('shell-output-copy'),
                tooltip: 'Copy output',
                onPressed: run == null
                    ? null
                    : () => send(
                        GuiIntentCopyShellOutput(
                          sessionId: sessionId,
                          runId: runKey,
                        ),
                      ),
                icon: const Icon(Icons.copy),
              ),
              if (run?.target case final target?)
                BlobMenu.sending(
                  target: target,
                  send: send,
                  // This view is a dialog over the session: it would
                  // cover the crop page.
                  onCrop: (target) {
                    Navigator.of(context).pop();
                    onCrop(target);
                  },
                ),
            ],
          ),
          body: run == null
              ? const Center(child: Text('This run is gone.'))
              : _Body(run: run, send: send),
        );
      },
    );
  }
}

class _Body extends StatefulWidget {
  const _Body({required this.run, required this.send});

  final ShellRunRow run;
  final SendIntent send;

  @override
  State<_Body> createState() => _BodyState();
}

class _BodyState extends State<_Body> {
  final _lines = OutputLines();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.labelSmall?.copyWith(color: colors.muted);
    final mono = theme.textTheme.bodySmall?.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
      height: 1.35,
    );
    final whole = widget.run.whole;
    final output = widget.run.output;
    final lines = _lines.of(whole);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
          child: Wrap(
            spacing: 8,
            runSpacing: 4,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              StateBadge(
                label: widget.run.stateLabel,
                color: colors.shellRun(widget.run.state),
              ),
              if (widget.run.wholeNote case final note?)
                Text(note, style: small),
            ],
          ),
        ),
        Expanded(
          child: whole == null
              ? Center(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (output != null) Text(output.label, style: small),
                      if (output != null && output.canDownload)
                        TextButton(
                          onPressed: () => widget.send.act(
                            ActionIntentDownloadBlob(blobId: output.blobId),
                          ),
                          child: const Text('Download'),
                        ),
                    ],
                  ),
                )
              : lines.isEmpty
              ? Center(child: Text('No output.', style: small))
              : SelectionArea(
                  child: ListView.builder(
                    key: const Key('shell-output-lines'),
                    padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
                    itemCount: lines.length,
                    itemBuilder: (context, i) => Text(lines[i], style: mono),
                  ),
                ),
        ),
      ],
    );
  }
}

/// The lines of a run's whole output, split once per distinct text: the
/// view rebuilds on every shell update, and the text can be 512 KiB.
class OutputLines {
  String? _of;
  List<String> _lines = const [];

  /// The lines of [whole]. A final line break ends the last line; it does
  /// not start one.
  List<String> of(String? whole) {
    if (whole == null || whole.isEmpty) return const [];
    if (whole == _of) return _lines;
    _of = whole;
    return _lines =
        (whole.endsWith('\n') ? whole.substring(0, whole.length - 1) : whole)
            .split('\n');
  }
}
