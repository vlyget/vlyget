# Apps that update themselves

Written before the code. It covers packages with `"updates": "self"`, such as Driftglass.

## The problem

Driftglass has its own updater (`src/update.rs`). It downloads the newest `.exe`, renames the
running one to `driftglass.old-0.5.2.exe`, puts the new one in its place and starts it. It
knows nothing about VlyGet, so afterwards:

- the folder `apps\driftglass\0.5.2` contains version 0.6.0
- VlyGet's record still says 0.5.2
- the original 0.5.2 program is gone

Trusting the record would then "update" 0.6.0 to 0.5.3, or roll back to a folder that doesn't
contain what its name says.

## Finding the version that is really there

Before every decision, VlyGet looks at the `run` program in the active folder:

1. Its SHA-256 matches the signed header: it's the version in the record.
2. It doesn't match, but has an ordinary version (`1.2.3`) in its Windows version resource:
   **that** is the installed version. The state is *updated itself*.
3. It doesn't match and has no readable version: the state is *changed*, version unknown.
   VlyGet says so and asks before replacing it, because it might be newer.

The same check runs for apps with `"updates": "vlyget"`. There, a mismatch means the file is
damaged or was changed by something else. It is reported, and never treated as an update.

`vlyget-publish pack` refuses a self-updating app whose `run` program doesn't have the
package's version in its version resource, because step 2 depends on it.

## Never going back by accident

"Is this newer?" is always answered with the version that is really there. If the app is
already at or past the version in the catalog, `update` does nothing. Installing an older
package needs the same confirmation as any other downgrade.

## Rollback

An in-place update destroys the original files, so VlyGet keeps the signed `.vly` of the
active and previous version of a self-updating app, in `apps\<id>\packages`. For Driftglass
that costs about 700 KB each.

When VlyGet replaces or rolls back an app that updated itself:

1. It closes the app.
2. It renames the folder to the version that is really in it (`0.5.2` to `0.6.0`), and records
   it as *updated itself* with the program's SHA-256 at that moment.
3. It prepares the target version. For a rollback that is the original version, unpacked
   again from the kept `.vly` with every check repeated.
4. It moves `current`, and keeps the renamed folder as the previous version.

| Before | Command | After |
|---|---|---|
| 0.5.2, updated itself to 0.6.0 | `rollback` | 0.5.2 from its kept package; previous is 0.6.0 |
| the same | `update` to 0.7.0 | 0.7.0; previous is 0.6.0 |
| the same, catalog has 0.6.0 | `update` | nothing to do |
| then after a rollback to 0.5.2 | `rollback` again | 0.6.0, exactly as the app left it |

All of this is one transaction, like any other change. If a step fails, the folder gets its old
name back and `current` still points to it.

## Limits

- **VlyGet can't vouch for what the app downloaded.** Its own updater decides what to trust.
  VlyGet shows such a version as "updated itself", never as "signed by vlyth".
- **The version comes from the program**, and is only as honest as the program.
- **Only the `run` program is checked for the version.** An app that updates other files but
  not that one looks unchanged. Repairing it puts every file from the package back.
- **A pin doesn't stop the app's own updater.** `pin` and `rollback` say this.
- **Windows' list of installed apps can show the old number** until the next change VlyGet makes to
  the app, or until `vlyget doctor --fix`.
- **An app's updater and VlyGet could run at the same moment.** VlyGet closes the app first and
  looks at the version again after that. An updater that runs as a separate process outside the
  app's folder isn't noticed.
- **If the kept package is missing or damaged**, the original version can't be brought back.
  Rollback then says so and changes nothing.
- **Versions withdrawn in the catalog** are matched by number, so a copy that updated itself to a
  withdrawn version gets the same warning.
