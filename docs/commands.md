# Commands, exit codes and JSON

```
vlyget install FILE.vly        Install or update an app from a file
vlyget uninstall APP           Remove an app. Its settings stay, unless you add --purge
vlyget rollback APP            Go back to the version before this one
vlyget list                    Show what's installed
vlyget info APP                Show more about an installed app
vlyget inspect FILE.vly        Check a file and show what's in it
vlyget unpack FILE.vly FOLDER  Get the files out without installing them
```

`vlyget help` lists the options. An option that a command doesn't have is an error, and isn't ignored.

VlyGet only asks if there's a person at an interactive terminal. Otherwise it stops with exit code 5
and says which option answers the question. `--yes` agrees to the ordinary questions, but not to
going back to an older version, ending an app or keeping two copies. Those have their own options.

## Exit codes

| Code | `error.code` | Meaning |
|---|---|---|
| 0 | | It worked |
| 1 | `failed` | Something went wrong. The message says what |
| 2 | `usage` | The command or its options aren't right |
| 3 | `not-found` | There's no such app, file or earlier version |
| 4 | `untrusted` | The package isn't signed by a trusted key, or is damaged |
| 5 | `needs-answer` | It needs an answer, and there's nobody to ask |
| 7 | `busy` | Another VlyGet was still working after 30 seconds |
| 8 | `app-running` | The app didn't close |
| 10 | `conflict` | It's already installed, newer, or something else is in the way |
| 12 | `cancelled` | You said no |

6, 9 and 11 are kept for the catalog and `doctor`. A code never changes its meaning.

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
| `install` | `app` (`id`, `name`), `version`, `from`, `reopened`. With `--dry-run`: `dryRun`, `action` (`install`, `update`, `repair` or `go back`), `isRunning`, `setup`, `changes` |
| `rollback` | `app`, `version`, `from`, `reopened`. With `--dry-run`: `dryRun`, `version`, `isRunning` |
| `uninstall` | `app`, `left`, `purged`. With `--dry-run`: `dryRun`, `isRunning`, `purge` |
| `list` | `apps`, each with `id`, `name`, `version`, `installedVersion`, `updatedItself`, `isDamaged`, `isRunning`, `previous`, `installed` |
| `info` | `app` as in `list`, and `details`, which is the [header](format.md) |
| `inspect` | `trusted`, `signedBy`, `sha256`, `size`, `details` |
| `unpack` | `folder` |

`version` is what's really there, and null if that isn't known. `installedVersion` is what VlyGet
installed. They differ if the app updated itself.
