# 0028 – Per-app keymap profiles

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006, ADR-0017, ADR-0027
- **Gate:** passed live on 2026-11-18: switching between `com.android.settings` and
  `dev.bdroid.pointertest` swapped the fallback and the per-app profile, and the bound
  keys changed behaviour; unit tests cover selection, fallback and reload

## Context

A keymap is tuned to one Android app: the same instance may run a game with FPS controls and a
media app where those keys should do nothing. XtMapper switches profiles by package and keeps
them inside Android. blackdroid's shell owns host input and has no ADB connection; the daemon
already owns the per-instance ADB server and knows when the guest is up. Detecting the
foreground app in the shell would mean a second ADB client, a second port allocation and a
second set of connection failures.

The instance-level profile (`keymaps/<instance>.json`, ADR-0017) remains the default for every
app. A per-app profile only overrides it while that package is in the foreground.

## Decision

- Store per-app profiles at `~/.config/bdroid/keymaps/<instance>/<package>.json`. The
  instance-level file stays where it is. A missing directory or a package without a file
  selects the instance fallback.
- Accept only Android package names: dot-separated Java identifiers, each starting with an
  ASCII letter or `_`, no separators, no `..`, no empty segment. The same check makes the
  package safe as one file name, so the marker file cannot select a path outside the profile
  directory. `bdroid-core::valid_package` owns the check.
- The daemon polls `adb shell dumpsys activity activities` every two seconds while the shell
  and the instance ADB server are both running. `topResumedActivity=` wins over
  `mResumedActivity:`, then `mFocusedApp=`, then `mCurrentFocus=`; if no line matches, one
  `dumpsys window` request is tried. The resumed activity is preferred because a notification
  shade or system dialog can hold focus while the game is still resumed.
- The package is published to
  `$XDG_RUNTIME_DIR/bdroid-shells/<instance>.foreground` with an atomic rename; an empty file
  means "no foreground package". A missing, empty or invalid file selects the fallback.
- Two consecutive ADB errors clear the marker, so one transient failure does not switch a
  game profile away. A successful poll resets the error count.
- The monitor starts when both the shell and ADB are up, and stops on `shell stop`, shell exit,
  `adb stop` or instance stop. Its stop flag is checked between polls and during the 2 s
  sleep; an in-flight `dumpsys` is bounded by a 5 s timeout.
- The shell receives `--profiles <dir>` and `--foreground <path>` even when the per-app
  directory does not exist yet, so creating it later needs no restart. It resolves the
  profile every 500 ms. A foreground change, a newly created profile file or a profile edit
  all produce one reload. A parse error keeps the current keymap and logs a warning; a removed
  profile with no fallback unloads the keymap and lifts every touch.
- A profile that uses `pointer: "mouse"` needs the relative-pointer helper. At instance start
  the daemon scans both the fallback and every per-app profile, so the helper is already up
  before a game profile is selected. If the shell later switches to a mouse profile and has
  no client yet, it connects to the existing socket lazily; without a socket it keeps the old
  profile and logs a warning. A mouse profile created after the container started needs an
  instance restart, because the helper is a container-lifetime process.
- `bdroid keymap path|show|validate|init` accept `--package <package>` and resolve the per-app
  path. Invalid package names are rejected by the CLI, not turned into a path.

## Proof

- `bdroid-core` tests the package-name rules, including `../escape`, `com..game`, separators,
  spaces and a leading digit, and the resulting file path.
- `bdroidd` tests the foreground parser (`topResumedActivity`, older `mResumedActivity`,
  `mFocusedApp`, `mCurrentFocus`, resumed-over-focused, `null`, malformed, system packages),
  that the per-app directory and foreground path reach the shell, that a per-app directory
  without a fallback still starts the shell, that a broken per-app profile does not block the
  shell, and that a per-app mouse profile requests the pointer helper.
- `bdroid-shell` tests foreground selection, fallback for a package without a profile and for
  an invalid/missing marker, a new profile file picked up without a foreground change, unload
  when no fallback exists, mtime/size reload, and the 500 ms throttle.
- The live gate passed on 2026-11-18: switching between `com.android.settings` and
  `dev.bdroid.pointertest` reloaded `mappings=1` (fallback) and `mappings=3` (per-app),
  and the bound keys changed behaviour without a shell or guest restart.

## Consequences

- The daemon spends two ADB shell calls every two seconds per running shell instance. This is
  the same order as the existing status polling and is negligible next to the guest itself.
- Foreground detection depends on `dumpsys` output, which varies across Android versions.
  The parser accepts four known shapes and falls back to the instance profile rather than
  guessing; a future Android that renames all of them loses per-app switching, not input.
- System UI packages (`android`, launchers, permission dialogs) also count as foreground. A
  profile can be created for them like for any package; without one, the fallback applies.
- The profile directory is a user-owned config directory, not a security boundary. Validation
  prevents path traversal, but a user can already edit their own profiles.
- The daemon's pointer-helper scan reads every `*.json` in the per-app directory at instance
  start. Broken files are ignored there; the shell reports them when selected.
- A per-app profile that is broken at shell startup does not block the shell, unlike a broken
  fallback, which still fails `session start` with a `Precondition` error.

## Alternatives

- **The shell polls ADB itself** — duplicates the per-instance server, port allocation and
  key staging, and makes the shell depend on ADB being reachable.
- **inotify on the marker and profile directory** — one more dependency and lifecycle for a
  file that changes at most once per app switch; 500 ms `stat` polling is simpler and bounded.
- **Only `dumpsys window`** — the focused window can be the notification shade while the game
  is resumed, which would switch to the wrong profile or the fallback.
- **Per-app profiles inside the scrcpy-mask JSON** — the format has no package field, and
  adding one would make existing profiles non-portable. Selection belongs to the file layout.
- **Port XtMapper's in-guest package observer** — the guest-side injector is explicitly out of
  scope (ADR-0006, ADR-0017).
