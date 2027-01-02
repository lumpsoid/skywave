#!/usr/bin/env python3
"""Measures which production lines no test runs, in Rust and in gui/lib.

usage: coverage.py run [rust] [gui]       run the tests with coverage (both by default)
       coverage.py report [PATH_PART...]  each file's lines no test ran, as line ranges

`run` prints a line per file, those with the most uncovered lines first, and
leaves lcov files for `report`, and the
tests' output, in target/coverage/. Rust test modules, tests/
directories, skywave-testkit and generated Dart are left out. A Dart file no
test imports is missing from Flutter's report; it is listed as such here.

Needs `rustup component add llvm-tools`, cargo-llvm-cov and cargo-nextest;
the gui part needs `rinf gen` to have run.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "coverage"
GENERATED = "gui/lib/src/bindings/"
LEFT_OUT = re.compile(r"^target/|/tests/|/tests\.rs$|^crates/skywave-testkit/|" + re.escape(GENERATED))
MODULE_FILE = re.compile(r"^(?:pub(?:\(crate\))? )?mod (\w+);$")
TEST_MODULE = re.compile(r"^#\[cfg\((all\()?test\b.*\)\]$")


PARTS = {
    "rust": (ROOT, ["cargo", "llvm-cov", "nextest", "--workspace", "--locked", "--no-fail-fast",
                    "--lcov", "--output-path", OUT / "rust.lcov"]),
    "gui": (ROOT / "gui", ["flutter", "test", "--coverage", "--coverage-path", OUT / "gui.lcov"]),
}


def run(parts):
    """Runs the tests of `parts` side by side; those that failed."""
    OUT.mkdir(parents=True, exist_ok=True)
    running = {}
    for part in parts:
        cwd, command = PARTS[part]
        with open(OUT / f"{part}.log", "w") as log:
            running[part] = subprocess.Popen(command, cwd=cwd, stdout=log, stderr=subprocess.STDOUT)
    return [part for part, tests in running.items() if tests.wait() != 0]


def read(lcov, base):
    """Each production file in `lcov`, with its lines and how often each ran."""
    files, lines = {}, {}
    for entry in lcov.read_text().splitlines():
        if entry.startswith("SF:"):
            path = Path(entry[3:])
            path = path if path.is_absolute() else base / path
            name = path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else None
            lines = {} if name is None or LEFT_OUT.search(name) else files.setdefault(name, {})
        elif entry.startswith("DA:"):
            line, hits = entry[3:].split(",")[:2]
            lines[int(line)] = lines.get(int(line), 0) + int(hits)
    test_files = set()
    for name, lines in files.items():
        if name.endswith(".rs"):
            path = ROOT / name
            source = path.read_text().splitlines()
            inside = path.parent if path.stem in ("lib", "main", "mod") else path.with_suffix("")
            for line in test_lines(source):
                lines.pop(line, None)
                if module := MODULE_FILE.match(source[line - 1]):
                    test_files.add((inside / f"{module[1]}.rs").relative_to(ROOT).as_posix())
    return {name: lines for name, lines in files.items() if name not in test_files}


def test_lines(source):
    """The lines of `source`'s top-level `#[cfg(test)]` items."""
    inside = False
    for number, text in enumerate(source, 1):
        if TEST_MODULE.match(text):
            inside = True
        if inside:
            yield number
            # rustfmt ends a top-level item at column 0.
            if text.startswith("}") or (text.endswith(";") and not text.startswith(" ")):
                inside = False


def measured():
    """Every file measured, and the Dart files no test imports."""
    files, unloaded = {}, []
    if (OUT / "rust.lcov").exists():
        files |= read(OUT / "rust.lcov", ROOT)
    if (OUT / "gui.lcov").exists():
        dart = read(OUT / "gui.lcov", ROOT / "gui")
        files |= dart
        sources = (path.relative_to(ROOT).as_posix() for path in (ROOT / "gui/lib").rglob("*.dart"))
        unloaded = sorted(name for name in sources if name not in dart and GENERATED not in name)
    return files, unloaded


def ranges(lines):
    """`lines`' uncovered ones as `from-to` ranges, joined over lines with no code."""
    runs, last_missed = [], False
    for line in sorted(lines):
        if lines[line]:
            last_missed = False
            continue
        if last_missed:
            runs[-1][1] = line
        else:
            runs.append([line, line])
        last_missed = True
    return " ".join(str(a) if a == b else f"{a}-{b}" for a, b in runs)


def main():
    command, *args = sys.argv[1:] or [""]
    if command == "run" and set(args) <= set(PARTS):
        failed = run(args or PARTS)
        files, unloaded = measured()
        rows = sorted(
            ((sum(not hits for hits in lines.values()), len(lines), name) for name, lines in files.items()),
            reverse=True,
        )
        print("missed  lines  covered  file")
        for missed, total, name in rows:
            if missed:
                print(f"{missed:6} {total:6} {100 * (total - missed) / total:7.1f}%  {name}")
        for name in unloaded:
            print(f"     -      -  no test imports it, or it has no code: {name}")
        if failed:
            logs = ", ".join(str(OUT / f"{part}.log") for part in failed)
            sys.exit(f"tests failed, so the lines they did not reach count as missed: see {logs}")
    elif command == "report":
        for name, lines in sorted(measured()[0].items()):
            missed = ranges(lines)
            if missed and (not args or any(part in name for part in args)):
                print(f"{name}: {missed}")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
