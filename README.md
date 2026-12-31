<img src="assets/icon.svg" width="64" height="64" alt="">

# VlyGet

A small package manager for vlyth's own Windows apps. It finds, installs, updates and removes them, and never
needs administrator access. An app comes as one signed `.vly` file, which also installs without internet.

> [!NOTE]
> There's no release yet. Before the first one, the developer has to create the keys and make this repository
> public. [What's left to do](docs/publishing.md#before-the-first-release)

## Install

VlyGet is for Windows 11 on an ordinary (x64) PC. Open PowerShell and run:

```powershell
irm https://github.com/vlyth-exe/vlyget/releases/latest/download/install.ps1 | iex
```

It downloads VlyGet, checks that it's the right file, and installs it for your account. It also adds `vlyget` to your
PATH, and opens `.vly` files with it unless you chose another program for them. You can
[read the script](packaging/install.ps1) first. Running it again repairs VlyGet or updates it.

To install apps straight away, add their names:

```powershell
& ([scriptblock]::Create((irm https://github.com/vlyth-exe/vlyget/releases/latest/download/install.ps1))) driftglass
```

## Use

```powershell
vlyget search dock
vlyget install driftglass       # or several at once, or a .vly file
vlyget update --all
vlyget rollback driftglass      # back to the version before
vlyget uninstall driftglass     # keeps its settings, unless you add --purge
vlyget doctor --fix             # finds problems, and repairs what's safe to repair
```

`vlyget help` lists everything. There's also [a page about all commands, exit codes and JSON](docs/commands.md), for
scripts and for setting up a new PC.

**Or double-click a `.vly` file.** A small window shows who signed it, what VlyGet will do and what the app changes.
Nothing is installed until you press the button.

## Is it safe?

VlyGet only installs packages signed with a key that's built into it. That shows a package is from vlyth and that
nobody changed it. There's no way around that check. Packages can't run install scripts. It doesn't show that an app is
free of mistakes, so if a version turns out to be bad, it's withdrawn: nobody can install it any more, and people who
have it are warned.

**This isn't Windows code signing.** That needs a certificate, which these apps and VlyGet don't have. Windows can't
tell who made them, so SmartScreen, Smart App Control or antivirus may still warn about an app or block it, and
Smart App Control may block VlyGet itself. VlyGet never turns these off, adds exceptions or gets around them. If one of
them blocks an app, you can only wait for it to become known, or not use it.

Commands that download a script and run it are also what some attacks look like. Only run one from a page you trust.
Antivirus may stop it for the same reason. You can then download `install.ps1`, read it, and run it from a file.

VlyGet goes online for the catalog and for downloads, both from GitHub. There are no accounts, and nothing is collected.

## Remove

```powershell
vlyget uninstall vlyget
```

or use **Settings → Apps → Installed apps**. If VlyGet has other apps installed, it asks first. They can stay and
keep working, but can't be updated or removed until VlyGet is installed again. Up to three small files can be left in
your temporary folder, because Windows doesn't let a program delete itself while it runs.

## Documents

For people who use it:

- [Commands, exit codes and JSON](docs/commands.md)
- [Apps that update themselves](docs/self-updating-apps.md)

For the developer:

- [Packaging an app](docs/packaging.md)
- [Publishing, the catalog and the website](docs/publishing.md)
- [Keys: creating, backing up, and what to do if one is lost or stolen](docs/keys.md)
- [The `.vly` and catalog formats](docs/format.md), with JSON Schemas for
  [`vlyget.json`](docs/schema/vlyget.schema.json), [the header](docs/schema/header.schema.json) and
  [the catalog](docs/schema/catalog.schema.json)
- [Decisions](docs/decisions.md)
- [Changes that Driftglass needs](docs/driftglass-changes.md)

## Development

You need [Rust](https://rustup.rs) 1.88 or newer and the "Desktop development with C++" part of the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```powershell
cargo test --workspace      # only uses temporary folders and a test registry key
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release
```

| Folder | What it is |
|---|---|
| `crates/vlyget-core` | All the logic. It never prints or shows anything |
| `crates/vlyget-cli` | `vlyget.exe`, and the launcher for terminal commands of apps |
| `crates/vlyget-window` | `vlyget-window.exe`, the small window that opens a `.vly` file |
| `crates/vlyget-publish` | For the developer: keys, packages, the catalog and the website. It never uploads anything |
| `packaging` | VlyGet's own package, its installer, and the script that builds a release |

A build only installs something once there are keys in `crates/vlyget-core/trusted-keys.txt`. See [Keys](docs/keys.md).

## License

[MIT](LICENSE)
