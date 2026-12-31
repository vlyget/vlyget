# Decisions

Small ones that were made while building. The newest are at the end.

## Packages

- **The catalog and packages share one signed envelope** (`VLYPKG` and `VLYCAT`), so there's one piece of
  code that checks signatures. It also means the catalog is a signed file with JSON in it, and not a bare `.json`.
- **The header has the packed size of each file.** A missing end is then noticed before anything is unpacked.
- **Pictures are ordinary files in `.vlyget/`**, checked like all others, instead of text inside the JSON.
- **Unknown fields are refused** in packages. A setting that VlyGet silently ignores would be worse.
- **Versions are three numbers.** There are no beta channels, so nothing else is needed. Driftglass has the same rule.
- **`dataFolders` was added.** `--purge` may only delete folders that the package declares, and nothing in
  the example declared them. They have to be below `%APPDATA%` or `%LOCALAPPDATA%`, and not one that apps share.
- **`helperArgs` was added.** After an update, VlyGet opens an app that was running. Driftglass' watchdog and
  timers are the same `.exe`, so without this a lone timer would make the docks open.
- **The mark of the web is passed on** from a downloaded `.vly` to its files. Not doing so would weaken SmartScreen.
- **A folder in `files` ends with `/`**, and takes everything in it.

## Installing

- **Every change is one transaction.** How to undo a step is written to `pending.json` before the step. A
  failure undoes everything, and so does the next VlyGet if the first one was killed.
- **`current` is changed in place**, which NTFS does in one step. To repair the active version, or to roll back an
  app that updated itself, the new folder needs the old one's name. `current` then leads to a second, complete
  copy in the meantime, so the app works at every moment.
- **Only one earlier version is kept.**
- **`--purge` is part of the same transaction.** If one settings folder is in use, nothing is removed.
- **Files that an app left in its own folder aren't deleted.** They're moved to `VlyGet\kept\<app>`, because
  they could be settings or saves. `--purge` deletes those too. Leftovers of the app's own updater are an exception.
- **The entry in Windows' list is recognised by its folder**, not by all of its values, because apps update
  the version in there.
- **If the Start menu already has a shortcut with that name, VlyGet doesn't add one.** It says so and carries on.
  A terminal command that's taken stops the install, because half of the commands would be confusing.
- **An app that VlyGet didn't install stops the install**, with the choices. `--keep-both` is the way past it.
- **Closing asks visible windows first**, and hidden ones only if that didn't help. Closing a hidden one can confuse an app.
- **`--force` ends processes with a window first**, and gives helpers time to notice. Driftglass' watchdog then
  brings the taskbar back.
- **Leftover "start at login" entries are reported, not removed.** VlyGet didn't make them.
- **Launchers are small `.exe` files**, not `.cmd`. Those change some arguments, and ask "Terminate batch job?" after Ctrl+C.
- **After `uninstall`, VlyGet's folder on the PATH is only removed if VlyGet added it**, and no other app needs it.

## Building

- **Tests run in a build that refuses to work outside a test folder** (`test-hooks`), so running one by mistake
  can't touch the real VlyGet or Driftglass.
- **`vlyget-publish keygen` refuses to write into a Git repository.**
- **Private keys are standard encrypted PKCS#8**, so they can be opened without this project.
- **The exit codes have gaps** where the catalog and `doctor` will need them.
- **No argument parser with macros.** `lexopt` has no dependencies, and there are few options.

## Dependencies

| Crate | For | Note |
|---|---|---|
| `windows` | Windows itself | Large to compile, but only what's used ends up in the `.exe`. Driftglass uses it too |
| `zstd` | Compression | The original C library, so building needs the Visual Studio build tools, as Rust on Windows does anyway |
| `ed25519-dalek`, `sha2` | Signatures and checksums | |
| `serde`, `serde_json` | JSON | |
| `lexopt` | Command lines | |
| `pkcs8`, `getrandom`, `rpassword` | Private keys | Only in `vlyget-publish` |
| `winresource` | The version inside our programs | Only while building |
| `proptest` | Random damaged input | Only for tests |
