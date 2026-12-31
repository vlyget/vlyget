# Publishing

Everything is signed on your PC. `vlyget-publish` never uploads anything. It says what to upload, and where.

Before the first time, [create the keys](keys.md) and make sure that the
[address of the catalog](decisions.md#the-catalog) is public.

## A new version

1. Build the app, then pack it. `--version` takes the place of the version in `vlyget.json`, so a script can set it.

   ```powershell
   vlyget-publish pack C:\driftglass\dist --manifest C:\driftglass\vlyget.json --version 0.6.1 --key "$HOME\Keys\package-2027.vlykey"
   ```

2. **You upload** `driftglass-0.6.1.vly`, for example to the GitHub release of that version.

3. Add it to the draft of the catalog, from the address where everyone gets it. This downloads and checks it.

   ```powershell
   vlyget-publish add https://github.com/driftglass-tb/driftglass/releases/download/v0.6.1/driftglass-0.6.1.vly
   ```

   For a new app, also say how people find it: `--keywords "dock,taskbar"`.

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
