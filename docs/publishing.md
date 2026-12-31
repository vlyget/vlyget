# Publishing

VlyGet itself and the catalog are signed on your PC. An app can be signed by its own release workflow on GitHub, as
Driftglass is. `vlyget-publish` never uploads anything. It says what to upload, and where.

## Before the first release

1. [Create the keys](keys.md), make backups, and add the public halves to `crates/vlyget-core/trusted-keys.txt`.
2. Make the repository `vlyget/vlyget` public. The catalog and the installer are downloaded from there.
3. Look at `.github/workflows/check.yml`, and run it if you want to. It only builds and tests.
4. Release VlyGet itself, as below. Its first catalog needs `--serial 1`.
5. Try the installer on a PC or a virtual machine with Smart App Control turned on, to know what people will see.

## A new version of VlyGet

1. Change `version` in `Cargo.toml`, and commit that.
2. Build everything. This asks for the passphrase of your package key:

   ```powershell
   .\packaging\build-release.ps1 -Key "$HOME\Keys\package-2027.vlykey"
   ```

3. **You upload** the three files in `dist` to a GitHub release called `v` and the version. The names have to stay as
   they are. Mark it as the latest release, because that's where `install.ps1` is downloaded from.
4. Go on with step 3 below, with the address that the script printed.

The installer has the SHA-256 of its download in it, so it only installs exactly this version. Everyone who
already has VlyGet gets the new one with `vlyget self-update` or `vlyget update --all`.

## Letting GitHub sign an app

Driftglass' [release workflow](https://github.com/driftglass-tb/driftglass/blob/main/.github/workflows/release.yml)
packs and signs its `.vly`. To turn that on, once VlyGet's repository is public:

1. [Create a package key](keys.md#a-key-for-github) only for GitHub, and add its public half to `trusted-keys.txt`.
2. In the settings of the app's repository, under **Secrets and variables → Actions**, add two secrets:
   `VLYGET_KEY`, with everything in the `.vlykey` file, and `VLYGET_PASSPHRASE`.
3. Add a variable there, `VLYGET_COMMIT`, with the full ID of the VlyGet commit that has the key. The workflow builds
   `vlyget-publish` from that one. Without this variable it makes no `.vly`.

`vlyget-publish` only takes `VLYGET_PASSPHRASE` for package keys. Signing the catalog always needs a person.

## A new version of an app

If GitHub signs it, start at step 3.

1. Build the app, then pack it. `--version` takes the place of the version in `vlyget.json`, so a script can set it.

   ```powershell
   vlyget-publish pack C:\driftglass\dist --manifest C:\driftglass\vlyget.json --version 0.6.1 --key "$HOME\Keys\package-2027.vlykey"
   ```

2. **You upload** `driftglass-0.6.1.vly`, for example to the GitHub release of that version.

3. Add it to the draft of the catalog, from the address where everyone gets it. This downloads and checks it.

   ```powershell
   vlyget-publish add https://github.com/driftglass-tb/driftglass/releases/download/v0.6.1/driftglass-0.6.1.vly
   ```

   - For a new app, also say how people find it: `--keywords "dock,taskbar"`.
   - If you also publish the `.exe` on its own, add `--exe` and its address. The website then links to it. It has
     to be exactly the file that's in the package.

4. Sign the catalog. This shows everything that changed. Read it, then type `yes`.

   ```powershell
   vlyget-publish sign-catalog --key "$HOME\Keys\catalog-2027.vlykey"
   ```

   The very first one also needs `--serial 1`.

5. **You upload** `catalog\catalog.vlycat`. Keep the `catalog` folder in Git: the next signing needs the last catalog.

6. Make the website again, and **upload** what's in the folder.

   ```powershell
   vlyget-publish site --out site
   ```

## Withdrawing a version

```powershell
vlyget-publish withdraw driftglass 0.6.1 --reason "Settings can get lost"
```

Then steps 4 to 6. From then on nobody can install that version. People who have it are warned, and offered the
newest good one. Leave the file where it is, so that the address keeps working for people who only want to look.

## Before it expires

A catalog is good for 90 days. After that VlyGet still works, but warns that it can't confirm anything. Sign it
again in time, also if nothing changed: steps 4 and 5.

## Checking a file

```powershell
vlyget-publish verify driftglass-0.6.1.vly
vlyget-publish verify catalog\catalog.vlycat
```
