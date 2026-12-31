# Commands, exit codes and JSON

```
vlyget search [TEXT]           Look for apps in the catalog
vlyget info APP                Show more about an app
vlyget install APP...          Install apps by name, a version as APP@1.2.3, or .vly files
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
  app gets the version it was pinned to. If the catalog no longer has that, it gets the newest one, with a warning.

## The catalog

`search`, `install`, `update` and `import` get the catalog again if the saved one is more than 6 hours old. If
that doesn't work, they use the last good one and say so. `refresh` always gets it. Everything else works offline.

If an installed version was withdrawn, `list`, `info` and `update` say so and which version to use instead. VlyGet
never changes it by itself. If the newest good version is older, going back needs `--allow-older`.

## VlyGet itself

VlyGet is a package too, called `vlyget`. So `update --all`, `rollback vlyget` and `install vlyget --repair` work for
it as for any app, also while it's running. `self-update` is short for `update vlyget`.

`uninstall vlyget` stops if there are other apps, unless you use `--keep-apps`. Those then still work, with their
shortcuts and commands. VlyGet's record of them stays, so if you install it again, it knows them.

## Doctor

`doctor` looks at the record, interrupted changes, the catalog, the PATH, and for each app at its files, `current`,
its shortcut, its commands, its entry in Windows' installed apps, `.vly` files and withdrawn versions. It changes nothing.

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
| 3 | `not-found` | There's no such app, file or earlier version |
| 4 | `untrusted` | The package isn't signed by a trusted key, or is damaged |
| 5 | `needs-answer` | It needs an answer, and there's nobody to ask |
| 6 | `network` | The catalog or a package can't be downloaded |
| 7 | `busy` | Another VlyGet was still working after 30 seconds |
| 8 | `app-running` | The app didn't close |
| 9 | `withdrawn` | That version was withdrawn, so it can't be installed |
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
| `install`, `import`, `update` with an app or `--all` | `results`, one for each app: `target` (as you typed it), `ok`, `app` (`id`, `name`), `version`, `action` (`install`, `update`, `repair`, `go back` or `none`), `setup`, `changes`, `isRunning`, `from`, `reopened`, and `error` if it failed. With `--dry-run` also `dryRun`. `import` also has `skipped` |
| `update` | `updates`, each with `id`, `from`, `to`, `pinned` |
| `search` | `apps`, each with `id`, `name`, `description`, `latest`, `installed` |
| `refresh` | `serial`, `apps` (how many), `expires` |
| `pin`, `unpin` | `app` as in `list` |
| `export` | `file`, `apps` (how many) |
| `rollback` | `app`, `version`, `from`, `reopened`. With `--dry-run`: `dryRun`, `version`, `isRunning` |
| `uninstall` | `app`, `left`, `purged`. With `--dry-run`: `dryRun`, `isRunning`, `purge` |
| `list` | `apps`, each with `id`, `name`, `version`, `installedVersion`, `updatedItself`, `isDamaged`, `isRunning`, `previous`, `installed`, `pinned`, `newer`, `withdrawn` (the reason) |
| `info` | `app` as in `list`, and `details`, which is the [header](format.md). If it isn't installed: `listed`, which is its entry in the [catalog](format.md#the-catalog) |
| `inspect` | `trusted`, `signedBy`, `sha256`, `size`, `details` |
| `unpack` | `folder` |
| `self-update` | As `update vlyget` |
| `doctor` | `findings` and `fixed`, each with `about`, `what`, `advice`, `canFix`, `isProblem` |

`version` is what's really there, and null if that isn't known. `installedVersion` is what VlyGet
installed. They differ if the app updated itself.
