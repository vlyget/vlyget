# Driftglass and VlyGet

Driftglass 0.6.0 already installs, updates, updates itself and rolls back with VlyGet. The versions after it also
have what's below.

## What Driftglass has for VlyGet

1. **`vlyget.json`**, in [its repository](https://github.com/driftglass-tb/driftglass/blob/main/vlyget.json).
   Don't pack 0.6.0 or older with it. They don't know `--before-uninstall`, and would open the docks instead.

2. **`--before-uninstall`**, for `beforeUninstall`. It gives the Windows taskbar back, like `--restore`, and turns off
   "Start at login" if that starts the copy that's being removed. `--restore` itself doesn't, because it's also
   the rescue for a hidden taskbar.

3. **The right version in Windows' settings** after it updates itself, also in VlyGet's entry. The old version writes it, so
   an update from 0.6.0 doesn't do this yet.

## For each release

The release workflow makes the `.vly` and attaches it next to the `.exe`, once
[signing on GitHub](publishing.md#letting-github-sign-an-app) is turned on. `src/update.rs` ignores files it doesn't
know, so older versions keep working. Then add it to the catalog. The two have the same `.exe`, so the website can link
to that with `vlyget-publish add … --exe …`.

To make one yourself, pack the `driftglass.exe` that the workflow attached, and not one that you built. `vlyget.json`
has no version, so add `--version` with the one of the release.

## Good to know

1. **Moving from the current installer.** VlyGet notices the copy in `%LOCALAPPDATA%\Programs\Driftglass` and
   asks people to remove it first. Settings stay, because they're in other folders. "Start at login" has to
   be turned on again, since that uninstaller removes it.

2. **"Get updates" and "Restore Windows Taskbar"** are shortcuts that the current installer adds. VlyGet
   only adds the one for the app. If the second is missed, a rescue in Driftglass' own menu or
   the command `driftglass --restore` could replace it. For the command, add `"driftglass": "driftglass.exe"`
   to `setup.commands`.

3. **Closing.** VlyGet sends `WM_CLOSE` to Driftglass' windows, as its own updater does, and waits for the
   watchdog and timers too. An open timer is closed, and isn't opened again after an update.
