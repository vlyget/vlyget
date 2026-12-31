# Packaging an app

An app needs one file, `vlyget.json`, in its repository. `vlyget-publish pack` turns that and the built app into
a `.vly`. Attach that to a release on GitHub, and everyone can install the app by the address of the repository.

## The smallest one

```json
{
  "schema": 1,
  "id": "driftglass",
  "name": "Driftglass",
  "description": "Docks, Start menu and quick settings for Windows 11",
  "license": "MIT",
  "homepage": "https://github.com/driftglass-tb/driftglass",
  "files": ["driftglass.exe"],
  "run": "driftglass.exe",
  "arch": "x64",
  "minWindows": "11"
}
```

```powershell
vlyget-publish pack target\release --manifest vlyget.json --version 0.6.0
```

`files` and `run` are in the folder that you pack, here `target\release`. Pictures are next to `vlyget.json`.
Only what's in `files` gets into the package.

To get help while typing, connect [`schema/vlyget.schema.json`](schema/vlyget.schema.json) to the file in your
editor's settings. A `$schema` line in the file itself doesn't work, because unknown fields are refused.

## All fields

| Field | What it's for |
|---|---|
| `schema` | Always `1` |
| `id` | What people type if the app is in the catalog, and its name in VlyGet once it's installed. Up to 40 lowercase letters, digits and hyphens. **It can never change** |
| `name` | What people see, also in the Start menu |
| `version` | Three numbers. Leave it out if you always use `--version` |
| `description` | One sentence, up to 300 characters |
| `license`, `homepage` | Such as `MIT`, and an address with `https://` |
| `files` | Paths with `/`. One that ends with `/` takes the whole folder |
| `run` | The `.exe` that the shortcut starts |
| `arch` | `x64` or `arm64` |
| `minWindows` | `10`, `11`, or a build such as `10.0.22631` |
| `shortcut` | `true` for an entry in the Start menu |
| `updates` | `self` if the app has its own updater. Otherwise leave it out |
| `beforeUninstall` | Arguments for `run`, to clean up before the app is removed. It gets 30 seconds |
| `helperArgs` | The first argument of processes that only help the app |
| `dataFolders` | Where the app keeps settings, below `%APPDATA%` or `%LOCALAPPDATA%` |
| `changes` | What the app changes on the PC. Up to 20 short sentences |
| `look` | `icon` and `banner`, both PNG, and `accent`, such as `#8450a0` |
| `setup.commands` | Terminal commands, such as `{ "driftglass": "driftglass.exe" }` |

`setup` will get `environment`, `fileTypes`, `links` and `startAtLogin` later. Using one now is an error.

## What an app should do

- **Keep settings in `%APPDATA%` or `%LOCALAPPDATA%`, never next to the `.exe`.** Each version has its own folder,
  and it's gone two updates later. VlyGet moves files it doesn't know to `VlyGet\kept`, but the app won't look there.
- **Close when its window gets `WM_CLOSE`.** VlyGet asks like that before an update, and waits 15 seconds.
- **Remember paths as they were started.** Apps are started through `…\apps\<id>\current\`, which stays the same after
  an update. `current_exe` in Rust gives that path. Don't resolve it to the real one, for example for "start at login".
- **Clean up in `beforeUninstall`** what VlyGet can't know about, such as "start at login". VlyGet only removes what it
  made itself.
- **Have the version in the `.exe`.** With `winresource`, that happens by itself. For `"updates": "self"` it's required.
- **Say everything in `changes`** that would surprise someone. It's the part that people read before they press Install.

## Helpers

If the app starts itself again for other jobs, list how those begin:

```json
"helperArgs": ["--watchdog", "--timer"]
```

VlyGet closes all of the app's processes for an update, and opens the app again if it was running. If only a
watchdog or a timer was running, it doesn't.

## Apps that update themselves

`"updates": "self"` lets the app replace its own `.exe` in the folder it was started from. VlyGet then looks at the
version that's really there, never goes back by accident, and keeps the package for `rollback`. A pin doesn't
stop the app's own updater. [How it works, and its limits](self-updating-apps.md)

## Trying it

```powershell
vlyget inspect driftglass-0.6.0.vly
vlyget install driftglass-0.6.0.vly --dry-run
```

`inspect` shows exactly what VlyGet reads from the package. Then [publish it](publishing.md).
