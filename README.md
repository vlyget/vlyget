<img src="assets/icon.svg" width="64" height="64" alt="">

# VlyGet

A small package manager for Windows apps on GitHub. It finds, installs, updates and removes them, and never needs
administrator access. Apps from its catalog can be installed by name, and any other one by the address of its repository.

> [!NOTE]
> There's no release yet. Before the first one, this repository has to be made public. [What's left to do](docs/publishing.md#before-the-first-release)

## Install

VlyGet is for Windows 11 on an ordinary (x64) PC. Open PowerShell and run:

```powershell
irm https://github.com/vlyget/vlyget/releases/latest/download/install.ps1 | iex
```

It downloads VlyGet, checks that it's the right file, and installs it for your account. It also adds `vlyget` to your
PATH, and opens `.vly` files with it unless you chose another program for them. You can
[read the script](packaging/install.ps1) first. Running it again repairs VlyGet or updates it.

To install apps straight away, add their names:

```powershell
& ([scriptblock]::Create((irm https://github.com/vlyget/vlyget/releases/latest/download/install.ps1))) driftglass
```

## Use

```powershell
vlyget search dock
vlyget install driftglass       # or several at once, or a .vly file
vlyget https://github.com/driftglass-tb/driftglass    # any app that has a .vly in its releases
vlyget update --all
vlyget rollback driftglass      # back to the version before
vlyget uninstall driftglass     # keeps its settings, unless you add --purge
vlyget doctor --fix             # finds problems, and repairs what's safe to repair
```

`vlyget help` lists everything. There's also [a page about all commands, exit codes and JSON](docs/commands.md), for
scripts and for setting up a new PC.

**Or double-click a `.vly` file.** A small window shows what it is, what VlyGet will do and what the app changes.
Nothing is installed until you press the button.

## Is it safe?

**That's for you to decide, app by app.** VlyGet doesn't check what an app does. Look at who made it and at its
repository before you install it. To help with that, VlyGet shows where an app comes from, what it will do on your PC, and
what the developer says the app changes. Then it asks.

- **Apps in the catalog were looked at once**, when they were added. That doesn't cover each update, and doesn't mean
  that they're free of mistakes.
- **For any other app, VlyGet says that nobody checked it.**
- **If an app or version turns out to be bad, it can be blocked.** Nobody can install it with VlyGet any more, and people
  who have it are warned.
- **An app's updates only come from the repository that it was installed from.** VlyGet checks that a download is the
  file that's there and isn't damaged. If someone takes over a developer's GitHub account, that doesn't help.
- **Packages can't run install scripts.**

**VlyGet has no Windows code signature**, and many apps don't either. Windows can't tell who made those, so
SmartScreen, Smart App Control or antivirus may still warn about an app or block it, and Smart App Control may block
VlyGet itself. VlyGet never turns these off, adds exceptions or gets around them. If one of them blocks an app, you can
only wait for it to become known, or not use it.

Commands that download a script and run it are also what some attacks look like. Only run one from a page you trust.
Antivirus may stop it for the same reason. You can then download `install.ps1`, read it, and run it from a file.

VlyGet goes online for the catalog, for the list of an app's versions and for downloads, all from GitHub. There are no
accounts, and nothing is collected.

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

For developers:

- [Packaging an app](docs/packaging.md)
- [Publishing an app, and getting it into the catalog](docs/publishing.md)
- [The `.vly` format and the catalog](docs/format.md), with JSON Schemas for
  [`vlyget.json`](docs/schema/vlyget.schema.json), [the header](docs/schema/header.schema.json) and
  [the catalog](docs/schema/catalog.schema.json)
- [Decisions](docs/decisions.md)
- [Driftglass and VlyGet](docs/driftglass-changes.md)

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
| `crates/vlyget-publish` | For developers: makes packages and the website. It never uploads anything |
| `catalog.json` | The apps that can be installed by name |
| `packaging` | VlyGet's own package, its installer, and the script that builds a release |

## License

[MIT](LICENSE)
