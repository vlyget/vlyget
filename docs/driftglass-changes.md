# Changes that Driftglass needs

Nothing in the Driftglass repository was changed. Without these, it already installs, updates, updates
itself and rolls back with VlyGet. Checked with 0.6.0 (`0d23e99`).

## Needed for a release

1. **Add `vlyget.json`.** `vlyget-publish pack` needs it:

   ```json
   {
     "schema": 1,
     "id": "driftglass",
     "name": "Driftglass",
     "version": "0.6.0",
     "description": "Docks, Start menu and quick settings for Windows 11",
     "license": "MIT",
     "homepage": "https://github.com/driftglass-tb/driftglass",
     "files": ["driftglass.exe"],
     "run": "driftglass.exe",
     "arch": "x64",
     "minWindows": "11",
     "shortcut": true,
     "updates": "self",
     "beforeUninstall": ["--restore"],
     "helperArgs": ["--watchdog", "--panel", "--timer"],
     "dataFolders": ["%APPDATA%\\Driftglass", "%LOCALAPPDATA%\\Driftglass"],
     "changes": [
       "Hides the Windows taskbar while running",
       "Uses a global keyboard hook",
       "Can start at login if you turn it on"
     ],
     "look": { "icon": "assets/icon.png", "accent": "#8450a0", "banner": null },
     "setup": { "commands": {} }
   }
   ```

   `helperArgs` and `dataFolders` weren't in your example. [Decisions](decisions.md) says why they're there.

2. **Attach the `.vly` to each release**, next to the `.exe`. The release workflow can't make it, because
   signing happens on your PC. `src/update.rs` ignores files it doesn't know, so older versions keep working.

   Pack the `driftglass.exe` that the workflow attached, and not one that you built yourself. Then the website can
   link to it with `vlyget-publish add … --exe …`, which needs the two to be the same file.

## Should be fixed

3. **Turn off "Start at login" before being removed.** The current uninstaller removes that `Run` entry if it
   leads to the installed copy. VlyGet doesn't, because it didn't make the entry. It only warns that it's
   left over. Driftglass could remove its own entry in a new mode, for example `--before-uninstall`, which
   also does what `--restore` does. `beforeUninstall` would then use that. `--restore` itself shouldn't do it,
   because it's also the rescue for a hidden taskbar.

4. **Update the version in VlyGet's entry too.** After updating itself, `register` in `src/update.rs` only
   changes `Uninstall\Driftglass`. VlyGet's entry is `Uninstall\VlyGet.driftglass`, with an
   `InstallLocation` that ends in `\driftglass\current`. If `register` also looked there, Windows'
   settings would show the right version straight away.

## Good to know

5. **Moving from the current installer.** VlyGet notices the copy in `%LOCALAPPDATA%\Programs\Driftglass` and
   asks people to remove it first. Settings stay, because they're in other folders. "Start at login" has to
   be turned on again, since that uninstaller removes it.

6. **"Get updates" and "Restore Windows Taskbar"** are shortcuts that the current installer adds. VlyGet
   only adds the one for the app. If the second is missed, a rescue in Driftglass' own menu or
   the command `driftglass --restore` could replace it. For the command, add `"driftglass": "driftglass.exe"`
   to `setup.commands`.

7. **Closing.** VlyGet sends `WM_CLOSE` to Driftglass' windows, as its own updater does, and waits for the
   watchdog and timers too. An open timer is closed, and isn't opened again after an update.
