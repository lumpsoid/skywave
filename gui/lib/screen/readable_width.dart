import 'package:material_ui/material_ui.dart';

/// Keeps a page's content to a readable width on wide windows, centred;
/// on a phone it is the whole width.
class ReadableWidth extends StatelessWidget {
  const ReadableWidth({required this.child, this.maxWidth = 840, super.key});

  final Widget child;
  final double maxWidth;

  @override
  Widget build(BuildContext context) {
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: maxWidth),
        child: child,
      ),
    );
  }
}

/// A back arrow that calls [onBack] while the page's screen says it can go
/// back inside the page (the session list's `canGoBack`); none otherwise.
Widget? backButton({required bool canGoBack, required VoidCallback onBack}) =>
    canGoBack ? BackButton(onPressed: onBack) : null;

/// A dialog built from state rather than pushed: it shows while its page
/// holds its prompt (in the screen Rust sent, or in the page's own state,
/// such as a rename being typed) and goes when that clears. A tap outside
/// it is [onDismiss].
class StateDialog extends StatelessWidget {
  const StateDialog({
    required this.child,
    required this.onDismiss,
    required this.label,
    super.key,
  });

  final Widget child;
  final VoidCallback onDismiss;

  /// What the barrier announces to screen readers.
  final String label;

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        ModalBarrier(
          color: Colors.black54,
          onDismiss: onDismiss,
          semanticsLabel: label,
        ),
        Center(child: child),
      ],
    );
  }
}
