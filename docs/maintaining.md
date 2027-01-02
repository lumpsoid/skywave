# Maintaining Skywave

The jobs that keep the project releasable, in the order you meet them.

## Fresh checkout

```sh
git clone git@github.com:lumpsoid/skywave.git && cd skywave
rustup show                                  # Rust per Cargo.toml's rust-version
cargo install rinf_cli --version 8.11.0 --locked
(cd gui && flutter pub get && rinf gen)      # Flutter 3.47.9; bindings are not committed
scripts/check.sh
```

For Android release builds, put `gui/android/key.properties` in place (see
[Signing key](#signing-key)); without it a release build is debug-signed.

## Everyday

- `scripts/check.sh` before pushing: the same gates as CI, in CI's order,
  stopping at the first failure. `--no-gui` skips the Flutter head.
- After a change to how the GUI and the hub are wired together (`main.dart`,
  `gui/lib/boot/`, `gui/native/hub/src/{lib,run,boot}.rs`, a new page), and
  before a release, run the app's real `main()` on the real hub. By hand: CI
  builds no app. It needs no server, and keeps its data in a temporary
  directory, never in yours:

  ```sh
  (cd gui && flutter test integration_test/main_test.dart -d linux)
  # without a window on your desktop (needs Xvfb):
  (cd gui && GDK_BACKEND=x11 xvfb-run -a flutter test integration_test/main_test.dart -d linux)
  ```

- To find what no test runs, measure line coverage of the Rust workspace and
  of `gui/lib`. It is a report to read, not a gate, and has no percentage to
  reach: look for a path whose break a user would notice.

  ```sh
  rustup component add llvm-tools                 # once
  cargo install cargo-llvm-cov cargo-nextest --locked
  scripts/coverage.py run                         # or `run rust`, `run gui`
  scripts/coverage.py report hub/src/run.rs       # the lines no test ran, by part of a path
  ```

  Three things it gets wrong. A process that is killed or replaced writes no
  counts, so `skywaved restart` and the hooks a child runs before `exec` look
  untested. `integration_test/main_test.dart` is not counted, so neither are
  `main()` and the signal streams that it covers. And the Kotlin in
  `gui/android` is not measured at all: only the device check below runs it.

- Every user-visible change adds a line to `CHANGELOG.md` under
  `[Unreleased]` (Added, Changed, Fixed, Removed).
- A wire change bumps `PROTOCOL_VERSION` once per batch and adds a
  migration step on both sides (CLAUDE.md, "Rules").

## Version

The version lives in two files that `scripts/version.sh` keeps in step:

| File | Holds |
|------|-------|
| `Cargo.toml` `[workspace.package] version` | `X.Y.Z`, every crate inherits it |
| `gui/pubspec.yaml` `version` | `X.Y.Z+N`; `N` is Android's `versionCode`, which must grow with every release |

```sh
scripts/version.sh show          # 0.1.0+1
scripts/version.sh check         # fails if the two disagree (CI runs it)
scripts/version.sh bump 0.2.0    # both files, N += 1, dates the changelog, refreshes Cargo.lock
```

Binaries and the app show `0.1.0 (2391c1d)`: the version and the commit,
from `crates/skywave-version`. Before 1.0, bump the minor version for a
release that breaks the wire protocol or stored data, the patch version
otherwise.

## Release

1. On an up-to-date, clean `main`: `scripts/version.sh bump X.Y.Z`.
2. Read the new `## [X.Y.Z]` section of `CHANGELOG.md` as a user would and
   fix it up.
3. Do the [device check](#device-check) on a build of this tree.
4. `git commit -m "chore(release): X.Y.Z" Cargo.toml Cargo.lock gui/pubspec.yaml CHANGELOG.md`
5. `git push origin main`: CI runs every gate on the release commit.
6. `scripts/release.sh`: checks the branch, the tree, that `HEAD` is
   `origin/main`, the versions, the changelog and that the `versionCode` is
   above every earlier tag's. Then it waits for CI on that commit (`gh`,
   signed in) and tags `vX.Y.Z`, with the changelog section as the message,
   only if CI passed. It runs no gates itself and never pushes. If CI
   fails, fix it on `main` and start again from step 5.
7. `git push origin vX.Y.Z`

The tag starts `.github/workflows/release.yml`. Its `verify` job runs
`scripts/release.sh verify vX.Y.Z`: the same release checks, plus that the
tag is annotated, names the version and is on `main`. Then it runs every CI
gate on the tagged commit (`ci.yml`, called as a reusable workflow) and,
beside them, builds:

- `skywave-X.Y.Z-x86_64-linux.tar.gz` and `skywave-X.Y.Z-aarch64-linux.tar.gz`:
  static (musl) `skywaved` and `skywave-tui`, the licenses, the README, the
  changelog and the systemd unit;
- `skywave-X.Y.Z.apk`, signed with the release key;

Only when the gates and the builds all pass does it publish them on a
GitHub release with `SHA256SUMS`, using the tag's annotation as the notes.
If the release fails, fix it on `main`, delete the tag locally and on
GitHub (`git push origin :vX.Y.Z`), and tag again. Never re-use a
published `versionCode`.

## Device check

Before every release, use the app on a phone as a user does. The suites run
on a desktop, where the app never sleeps and no Kotlin runs: 0.6.1 passed
them all and died at the first typed draft.

Build and install the release app, over the last release so that the stored
data migrates (`-r` keeps it; both must have the same signature, so this
needs `key.properties`):

```sh
(cd gui && flutter build apk --release)
adb install -r gui/build/app/outputs/flutter-apk/app-release.apk
adb logcat -c
```

With the phone paired to a running `skywaved`, in this order:

1. Open a session. Its timeline shows, and the link says it is online.
2. Type a draft and wait five seconds without sending. Type more: the app
   still answers.
3. Send the message. The agent's answer comes in.
4. Switch to Shell and run a command (`sleep 3; date`). It shows as running,
   then with its output.
5. Switch to Chat and back to Shell. Each shows what it did before.
6. Type a draft, go back to the list and open the session again. The draft is
   still there.
7. Leave the app for a minute, with Stay connected off, and send the session
   a message from another device meanwhile. Return: the message shows without
   a tap on Retry.
8. Swipe the app away from the recent apps and open it. The session and the
   draft are still there.

Then look for a failure the app did not show. This should print nothing:

```sh
adb logcat -d | grep -E 'panicked|engine failed|FATAL EXCEPTION'
```

A step that fails stops the release. Fix it on `main`, with a test that fails
without the fix, and start the check again from step 1.

## Signing key

Android only updates an app signed with the same key, so this key is for
the life of the app.

Create it once, outside the repo:

```sh
keytool -genkeypair -v -keystore ~/keys/skywave-upload.jks -alias skywave \
  -keyalg RSA -keysize 4096 -validity 36500
chmod 600 ~/keys/skywave-upload.jks
```

Save the keystore file and both passwords in a password manager. A lost
key means no more updates for anyone who installed the app.

Local release builds read `gui/android/key.properties` (gitignored):

```properties
storeFile=/home/you/keys/skywave-upload.jks
storePassword=...
keyAlias=skywave
keyPassword=...
```

The release workflow reads the same from repository secrets, and fails
without them rather than publish a debug-signed APK:

```sh
base64 -w0 ~/keys/skywave-upload.jks | gh secret set ANDROID_KEYSTORE_BASE64 -R lumpsoid/skywave
gh secret set ANDROID_KEYSTORE_PASSWORD -R lumpsoid/skywave   # prompts
gh secret set ANDROID_KEY_ALIAS -R lumpsoid/skywave
gh secret set ANDROID_KEY_PASSWORD -R lumpsoid/skywave
```

Check a build's certificate with a single build-tools version:

```sh
$ANDROID_HOME/build-tools/<version>/apksigner verify --print-certs app-release.apk
```

It must show your CN, not `CN=Android Debug`.

## Dependency updates

Dependabot opens weekly grouped pull requests for Cargo, pub, Gradle and
GitHub Actions; CI runs on each. Merge them when green. These move by hand,
together:

- **rinf**: the crate (`Cargo.toml`, `rinf = "X"`), the Dart package
  vendored in `gui/third_party/rinf` (with its cargokit patch, see
  `gui/pubspec.yaml`), and `RINF_CLI_VERSION` in both workflows plus the
  `cargo install rinf_cli` lines in CONTRIBUTING.md and this file.
  Dependabot ignores rinf.
- **Rust**: `rust-version` in `Cargo.toml`. The workflows install that
  version, so CI follows the bump.
- **Flutter**: pinned to 3.47.9 (`flutter-version` in both workflows, and
  CONTRIBUTING.md). Not 3.50: its Linux Wayland renderer can deadlock
  (flutter/flutter#196529, see `gui/lib/boot/startup_page.dart`). Move the
  pin only after running the Linux desktop app on the new version; the
  `sdk` constraint in `gui/pubspec.yaml` must still resolve on it.
- **Claude Code**: after a `claude` upgrade, run `skywave-claude-compat
  --quick`, then `--full` (see `docs/agents/claude-code.md`).

## One-time GitHub settings

- Description and topics (`coding-agent`, `claude-code`, `remote`,
  `offline-first`, `rust`, `flutter`).
- Settings → Code security: Dependabot alerts and security updates on.
- Settings → Actions → General: workflow permissions "Read repository
  contents" (the release job asks for write itself).
- Optional: a branch rule on `main` that requires the CI checks `rust` and
  `gui` to pass.
- The four signing secrets above.
