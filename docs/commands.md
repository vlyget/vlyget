# Commands, exit codes and JSON

```
vlyget search [TEXT]           Look for apps in the catalog, which were all approved
vlyget info APP                Show more about an app
vlyget install APP...          Install apps by name, by address or from .vly files. APP@1.2.3 for a version
vlyget https://github.com/...  Short for: vlyget install https://github.com/...
vlyget update                  Show which apps have a newer version
vlyget update APP | --all      Update one app, or all of them
vlyget uninstall APP           Remove an app. Its settings stay, unless you add --purge
vlyget list                    Show what's installed
vlyget rollback APP            Go back to the version before this one
vlyget pin APP                 Make update leave an app alone, until: vlyget unpin APP
vlyget refresh                 Get the newest catalog now
vlyget export FILE             Save which apps are installed, with their pins
vlyget import FILE             Install the apps from such a list
vlyget inspect FILE.vly        Check a file and show what's in it
vlyget unpack FILE.vly FOLDER  Get the files out without installing them
vlyget doctor [--fix]          Look for problems, and repair what's safe to repair
vlyget self-update             Update VlyGet itself
```

`vlyget help` lists the options. An option that a command doesn't have is an error, and isn't ignored.

VlyGet only asks if there's a person at an interactive terminal. Otherwise it stops with exit code 5
and says which option answers the question. `--yes` agrees to the ordinary questions, but not to
going back to an older version, ending an app, keeping two copies, or removing VlyGet while it has other apps
installed. Those have their own options.

## A new PC

```powershell
vlyget install driftglass another-app --yes
```

or, with a list from the old one:

```powershell
vlyget export apps.json          # on the old PC
vlyget import apps.json --yes    # on the new one
```

- If one app fails, the others are still installed. At the end there's a summary, and a failing exit code.
- An app that's already there, and isn't older than asked for, counts as done.
- `import` skips apps that are installed. It installs the newest version of the others, except that a pinned
  app gets the version it was pinned to. If that can't be had any more, it gets the newest one, with a warning.
- The list has the address of each app, so apps that aren't in the catalog are installed too.

## Where apps come from

- **By name**, such as `driftglass`: the catalog says which repository that is. Those apps were approved.
- **By address**, such as `https://github.com/driftglass-tb/driftglass`: any public repository on GitHub that has a
  release with a `.vly` in it. If it isn't in the catalog, VlyGet says so. Add `@1.2.3` for a version.
- **From a `.vly` file.** VlyGet can't tell who made it.

VlyGet remembers the repository, and `update` looks there. After that, the app's own name works for every command. An
app from a file is only updated if the catalog has its name. An app from another repository can't take the place of
one that's installed or in the catalog, whatever ID it has.

`search`, `install`, `update` and `import` get the catalog again if the saved one is more than 6 hours old. If that
doesn't work, they use the last good one and say so. `refresh` always gets it. `install` and `update` also ask GitHub
which versions there are. GitHub answers 60 such questions an hour for everyone behind one internet connection.
`list` shows what `update` found the last time. Everything else works offline.

If an app or version that's installed was blocked, `list`, `info` and `update` say so and what to do. VlyGet never
changes or removes it by itself. If the newest good version is older, going back needs `--allow-older`.

## VlyGet itself

VlyGet is a package too, called `vlyget`. So `update --all`, `rollback vlyget` and `install vlyget --repair` work for
it as for any app, also while it's running. `self-update` is short for `update vlyget`.

`uninstall vlyget` stops if there are other apps, unless you use `--keep-apps`. Those then still work, with their
shortcuts and commands. VlyGet's record of them stays, so if you install it again, it knows them.

## Doctor

`doctor` looks at the record, interrupted changes, the catalog, the PATH, and for each app at its files, `current`,
its shortcut, its commands, its entry in Windows' installed apps, `.vly` files and blocked versions. It changes nothing.

`--fix` puts back what VlyGet had made and is missing or out of date, undoes interrupted changes, brings back a damaged
record from its copy, and gets a new catalog. It never:

- replaces an app's files. For that it shows the command, such as `vlyget install driftglass --repair`
- touches something that another program or you changed. That's shown, and the rest is still repaired
- removes an app, or changes its version

If you deleted an app's shortcut on purpose, `--fix` brings it back.

## Exit codes

| Code | `error.code` | Meaning |
|---|---|---|
| 0 | | It worked |
| 1 | `failed` | Something went wrong. The message says what |
| 2 | `usage` | The command or its options aren't right |
| 3 | `not-found` | There's no such app, repository, file or version |
| 4 | `damaged` | The package or download is damaged, or isn't what it should be |
| 5 | `needs-answer` | It needs an answer, and there's nobody to ask |
| 6 | `network` | The catalog or a package can't be downloaded, or GitHub doesn't answer |
| 7 | `busy` | Another VlyGet was still working after 30 seconds |
| 8 | `app-running` | The app didn't close |
| 9 | `blocked` | That app or version is blocked, so it can't be installed |
| 10 | `conflict` | It's already installed, newer, or something else is in the way |
| 11 | `problems` | `doctor` found problems that are still there |
| 12 | `cancelled` | You said no |

A code never changes its meaning. If several apps failed in the same way, that's the
code. If they failed in different ways, it's 1.

## JSON

With `--json`, stdout has exactly one JSON object and stderr stays empty. It never asks anything, so
commands that change something need `--yes` or `--dry-run`.

Every answer has `ok` and `warnings`. If `ok` is false, there's also:

```json
{ "error": { "code": "conflict", "what": "…", "changed": null, "next": "…" } }
```

`changed` is null if nothing was changed, and otherwise says what was.

| Command | Fields |
|---|---|
| `install`, `import`, `update` with an app or `--all` | `results`, one for each app: `target` (as you typed it), `ok`, `app` (`id`, `name`), `version`, `repo` (null for a file), `approved`, `action` (`install`, `update`, `repair`, `go back` or `none`), `setup`, `changes`, `isRunning`, `from`, `reopened`, and `error` if it failed. With `--dry-run` also `dryRun`. `import` also has `skipped` |
| `update` | `updates`, each with `id`, `from`, `to`, `pinned`, and `unchecked`, the IDs of apps whose releases couldn't be read |
| `search` | `apps`, each with `id`, `name`, `description`, `repo`, `installed` |
| `refresh` | `apps` (how many) |
| `pin`, `unpin` | `app` as in `list` |
| `export` | `file`, `apps` (how many) |
| `rollback` | `app`, `version`, `from`, `reopened`. With `--dry-run`: `dryRun`, `version`, `isRunning` |
| `uninstall` | `app`, `left`, `purged`. With `--dry-run`: `dryRun`, `isRunning`, `purge` |
| `list` | `apps`, each with `id`, `name`, `version`, `installedVersion`, `updatedItself`, `isDamaged`, `isRunning`, `repo`, `previous`, `installed`, `pinned`, `newer`, `blocked` (the reason) |
| `info` | `app` as in `list`, and `details`, which is the [header](format.md). If it isn't installed: `listed`, which is its entry in the [catalog](format.md#the-catalog), and `releases` |
| `inspect` | `sha256`, `size`, `details` |
| `unpack` | `folder` |
| `self-update` | As `update vlyget` |
| `doctor` | `findings` and `fixed`, each with `about`, `what`, `advice`, `canFix`, `isProblem` |

`version` is what's really there, and null if that isn't known. `installedVersion` is what VlyGet
installed. They differ if the app updated itself.
