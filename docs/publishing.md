# Publishing

Nothing is signed, so there are no keys. An app is published by attaching its `.vly` to a release on GitHub.

## An app

1. [Write a `vlyget.json`](packaging.md), and make the package from the built app:

   ```powershell
   vlyget-publish pack dist --manifest vlyget.json --version 1.2.3 --out dist\my-app-1.2.3.vly
   ```

2. Attach it to a release with the tag `v1.2.3`. There can be other files too, but only one `.vly`.

Now anyone can install it with `vlyget https://github.com/owner/name`, and `vlyget update` finds each new release.
The website of GitHub shows a pre-release to everyone, but VlyGet doesn't use those.

**In a workflow**, get the tool with `cargo install --git https://github.com/vlyget/vlyget --rev <commit> --locked
vlyget-publish`. Driftglass' [release workflow](https://github.com/driftglass-tb/driftglass/blob/main/.github/workflows/release.yml)
does that once its variable `VLYGET_COMMIT` has the full ID of a commit here. It needs no secrets.

## Getting into the catalog

An app in the catalog can be installed by its name, and is in `vlyget search` and on the website.

1. Add it to [`catalog.json`](../catalog.json) in a pull request. [What the fields mean](format.md#the-catalog)
2. Check it with `vlyget-publish verify catalog.json`. The tests do the same.

**Merging it is the approval.** Before that, look at who the developer is, what the app does, its `vlyget.json` and its
newest release. `vlyget install <address> --dry-run` shows what it would do.

It approves the repository, with all of its later releases. Nobody looks at those before people get them.

## Blocking something

If a version is bad, add it with the reason. VlyGet shows that to people, so make it a short sentence:

```json
"blockedVersions": { "1.2.3": "Settings can get lost" }
```

For a whole app, also one that was never approved, use `"blocked": "It steals passwords"` in its entry. Don't just
remove the entry: then its name no longer works, but it can still be installed by its address, and nobody who has it
is warned.

VlyGet then refuses to install it from anywhere, and warns people who have it. It takes up to 6 hours until everyone
who uses VlyGet has the new catalog. Nothing is uninstalled.

## Who can change the catalog

Whoever can push to `master` decides what a name means, and which VlyGet everyone gets. In the settings on GitHub:

- require two-factor authentication for everyone in the organization
- require a pull request and an approval for `master`
- only give write access to people you'd trust with all of this

## A new version of VlyGet

1. Change `version` in `Cargo.toml`, and commit that.
2. Run `.\packaging\build-release.ps1`.
3. **You upload** the three files in `dist` to a GitHub release called `v` and the version. The names have to stay as
   they are. Mark it as the latest release, because that's where `install.ps1` is downloaded from.

The installer has the SHA-256 of its download in it, so it only installs exactly this version. Everyone who already has
VlyGet gets the new one with `vlyget self-update` or `vlyget update --all`.

## The website

`vlyget-publish site --out site` makes it from the catalog. **You upload** what's in that folder.

## Before the first release

1. Make the repository `vlyget/vlyget` public. The catalog and the installer are downloaded from there.
2. Release VlyGet itself, as above.
3. Try the installer on a PC or a virtual machine with Smart App Control turned on, to know what people will see.
