import 'package:skywave_gui/workdir/opening.dart';
import 'package:skywave_gui/workdir/pushing.dart';
import 'package:skywave_gui/workdir/saving.dart';

/// What the workdir page asks of the system for files: open one, open one as
/// text, save one where the user picks, and pick one to push. Tests pass
/// their own.
class WorkdirFiles {
  const WorkdirFiles({
    required this.open,
    required this.openText,
    required this.save,
    required this.pick,
  });

  final OpenWorkdirFile open;
  final OpenTextFile openText;
  final SaveWorkdirFile save;
  final PickPushFile pick;
}

/// The platform's own.
const platformWorkdirFiles = WorkdirFiles(
  open: platformOpenWorkdirFile,
  openText: platformOpenTextFile,
  save: platformSaveWorkdirFile,
  pick: platformPickPushFile,
);
