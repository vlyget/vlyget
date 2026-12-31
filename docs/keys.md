# Keys

VlyGet trusts the public keys in [`trusted-keys.txt`](../crates/vlyget-core/trusted-keys.txt), which are
built into it. Nothing else can add one, and there's no "install anyway".

There are two kinds, and one can't do the other's job:

- a **package** key signs `.vly` files
- a **catalog** key signs the catalog

## Creating them

Do this once, on your own PC, in a folder that isn't in a Git repository:

```powershell
vlyget-publish keygen --kind package --out "$HOME\Keys\package-2027.vlykey"
vlyget-publish keygen --kind catalog --out "$HOME\Keys\catalog-2027.vlykey"
```

Each asks for a passphrase of at least 12 characters, and prints a line for `trusted-keys.txt`. That
line is public. Add both, and build VlyGet again.

Also create a second, spare package key now, and add it to `trusted-keys.txt` too. If you ever lose
the first one, every VlyGet already trusts the spare, and nobody has to reinstall anything.

The private key is a standard encrypted PKCS#8 key (scrypt and AES) inside a small JSON file. If
`vlyget-publish` ever stops working, OpenSSL can still open it.

## A key for GitHub

If GitHub signs an app, give it a package key of its own:

```powershell
vlyget-publish keygen --kind package --out "$HOME\Keys\package-github.vlykey"
```

Add its public line to `trusted-keys.txt` too. [Publishing](publishing.md#letting-github-sign-an-app) says where the
rest goes. Never put another key on GitHub, least of all the catalog key. Whoever gets into the repository could take
this one, and sign any app with it. They still couldn't offer it to everyone, because that takes the catalog. And you
can remove this key in a VlyGet that's signed with one of the others.

## Backups

- Copy each `.vlykey` to two places that aren't this PC, such as a USB stick in a drawer and an
  encrypted cloud folder.
- Keep the passphrases in your password manager, not next to the keys.
- Keep the spare key **only** in the backups, not on this PC. Then whoever gets into this PC doesn't
  get both.
- Try a backup once: `vlyget-publish pack` with the copied key should say that VlyGet accepts the result.

## If a key is lost

Nothing is in danger, but you can't sign with it any more.

1. Get the spare from your backups and sign with that. Existing VlyGets already trust it.
2. Create a new spare, add it to `trusted-keys.txt`, and release a VlyGet signed with the key you have.
3. Leave the lost key in `trusted-keys.txt` for as long as packages signed with it should install.

Without a spare, nobody's VlyGet accepts a new key. Everyone then has to install VlyGet again with `install.ps1`.

## If a key is stolen, or might be

Whoever has it and its passphrase can make packages that VlyGet accepts. Act on the same day:

1. **Remove** the key from `trusted-keys.txt`, and add a new one.
2. Release a VlyGet with that list, signed with the **spare** key.
3. Sign the current version of each app again with the spare or new key, and publish those.
4. If it was the catalog key, publish a new catalog with a higher serial number.
5. Say publicly what happened, and from which date packages shouldn't be trusted.

A VlyGet that hasn't updated still trusts the stolen key. That can't be avoided without a server that
is asked every time, so telling people is part of the plan.

## Test keys

[`test-keys.txt`](../crates/vlyget-core/test-keys.txt) has keys whose private halves are in the source
code. Only builds with the `test-hooks` feature trust them. Such builds say "(for tests)" and only
work in a temporary folder. A release build with that feature, or with a test key in
`trusted-keys.txt`, fails.
