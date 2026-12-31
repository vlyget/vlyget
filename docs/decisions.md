# Decisions

Small ones that were made while building. The newest are at the end.

## Packages

- **Nothing is signed.** The first design signed packages and the catalog with separate keys. For apps that build on
  GitHub, the keys would have been there too, so a signature would only have shown what HTTPS and a GitHub account
  already do. It works like Scoop instead: you decide whom to trust. The catalog is a list of apps that were approved. If
  signatures are ever needed, an ordinary update can add them.
- **A package still has checksums**, of its header and of each file. They find damage, not attacks.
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

## The catalog, and apps from elsewhere

- **The catalog only has names, and which repository each is.** Versions come from the releases there, so an app can be
  updated without anyone changing the catalog. The price is that nobody looks at an update before people get it.
- **It's one plain file, `catalog.json`,** and not one for each app. VlyGet can then get it in one go, without a workflow
  that puts it together.
- **Its address is built in**: `https://raw.githubusercontent.com/vlyget/vlyget/master/catalog.json`. The `vlyget`
  repository **has to be made public before the first release**, because every VlyGet keeps asking there.
- **6 hours** is how old the saved catalog can be before it's fetched again.
- **Any repository on GitHub works by its address**, but only GitHub. Its releases are one known way to find versions.
- **An app belongs to the repository it came from.** Anyone can write any ID in a package, so one from another repository
  can't replace an installed app, or use the ID of one in the catalog. Moving means uninstalling first. Settings stay.
- **If a repository moves on GitHub**, its old address leads to the new one, until someone else makes a repository with the
  old name. That one would then be trusted. So after a move, correct the catalog.
- **A file has no repository.** Opening one is the user's decision, but doesn't change where updates come from.
- **What GitHub says is asked with its API**, without an account. That allows 60 questions an hour, which is enough.
- **Apps that aren't in the catalog are marked as downloads**, so that Windows checks their programs with SmartScreen.
- **Installing something that's already there is fine by name**, so that a script for a new PC can run twice. With a
  file it's still an error, because then someone wanted exactly that file.
- **Blocking stops an install from anywhere**, and there's no way past it. `rollback` doesn't go to a blocked version either.
- **It never uninstalls anything.** Removing apps from other people's PCs is more power than this should have.
- **`update --all` never goes back to an older version**, also if the installed one was blocked. It only warns.
- **`APP@1.2.3`** installs an older version. `import` needed it for pinned apps.
- **A list from `export` is JSON with IDs, versions, pins and repositories.** The version only counts for pinned apps.
- **The website has no scripts at all**, and a policy that stops a browser from running any. There's no search on it
  yet, because the list is short. It has no versions either, because the catalog has none.
- **Downloads use WinHTTP**, with code from Driftglass. It knows the PC's proxy and certificates, and needs no extra crate.

## The install window

- **Plain Win32 with Windows' own text and buttons**, chosen by the maintainer. It needs no new crate, and screen
  readers and the keyboard work without extra code. Only the colours are drawn by VlyGet.
- **It's a dialog**, because screen readers read all of the text of one when it opens. Later pages are announced.
- **The files in the package are checked after the window is there.** The header is checked
  before. If a file turns out to be damaged, the window changes to "can't be installed".
- **"Get" downloads the newer version and shows it**, instead of installing it right away. What it changes can be
  different from the file that was opened, and nothing is installed that wasn't shown first.
- **If the newer version is the one that's installed**, there's nothing to get, so the button is "Open".
- **Someone who has a blocked version** and opens an older good one gets "Go back" as the main button, not "Keep".
- **An app that VlyGet didn't install**: the main button opens Windows' installed apps, to remove it there. Installing
  a second copy is the other button. When someone comes back to the window, it looks again.
- **After an update that opened the app again, there's only "Close".** "Open" would start a second copy of it.
- **The "already installed" page is short**, as in the mockup that was approved.
- **It never ends an app by force.** That's only in the terminal, with `--force`.
- **While something happens, no button has the focus**, so a second Enter doesn't cancel it.
- **The accent colour** is made lighter or darker until the button stands out (contrast of 3) and its text can be read
  (4.5). In a contrast theme, only the theme's colours are used.
- **A banner** is as wide as the window, and at most 140 pixels high. A taller one is cut at the top and bottom.

## Opening `.vly` files

- **It comes with VlyGet's own package**, so installing, updating and removing it is one transaction like
  everything else, and `vlyget uninstall vlyget` takes it away again.
- **If another program is already the usual one for `.vly`, for this user or for everyone, that stays.** VlyGet is then only in "Open with". What someone
  chose in Windows itself is stored in another place, which VlyGet never touches.

## VlyGet itself

- **It's a package like any other**, with the ID `vlyget`. So installing, updating, repairing, going back and removing it
  use the same code, and are undone in the same way if something fails.
- **It isn't closed to change it.** Windows doesn't let a running program be deleted, but it can be moved. When a folder
  has to go, VlyGet first moves its running programs out of it. After an uninstall those are in the temporary folder. The
  alternative was a second program or script that waits and deletes them, which is what malware does too.
- **The record has a copy that's always as new as itself**, so `doctor --fix` can bring it back without losing anything.
- **`doctor --fix` doesn't replace an app's files.** It only shows the command. That needs a download, and the
  damaged file may be something the user changed.
- **The installer brings a zip with `vlyget.exe` and VlyGet's own package.** The script checks the SHA-256 of the zip,
  and that `vlyget.exe` checks the package and installs it. So the script itself is short.
- **The installer comes from the latest GitHub release**, not from the repository. It's made for one version, so it
  belongs to the files of that version.
- **`irm … | iex` can't pass names of apps.** The command with `[scriptblock]::Create` can, and is only shown where it's needed.
- **While this was built, Microsoft Defender blocked a command line** that had these install commands in it, as
  `ClickFix`. That's its name for pages that trick people into running a download. It didn't mind the script or typing the
  commands into PowerShell. The README says that antivirus can object, and what to do then.
- **The check workflow runs for each pull request**, because those can come from anyone who wants an app in the catalog.

## Building

- **Tests run in a build that refuses to work outside a test folder** (`test-hooks`), so running one by mistake
  can't touch the real VlyGet or Driftglass.
- **The exit codes have gaps** where the catalog and `doctor` will need them.
- **No argument parser with macros.** `lexopt` has no dependencies, and there are few options.

## Dependencies

| Crate | For | Note |
|---|---|---|
| `windows` | Windows itself | Large to compile, but only what's used ends up in the `.exe`. Driftglass uses it too |
| `zstd` | Compression | The original C library, so building needs the Visual Studio build tools, as Rust on Windows does anyway |
| `sha2` | Checksums | |
| `serde`, `serde_json` | JSON | |
| `lexopt` | Command lines | |
| `winresource` | The version inside our programs | Only while building |
| `proptest` | Random damaged input | Only for tests |
