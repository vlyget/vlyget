<img src="assets/icon.svg" width="64" height="64" alt="">

# VlyGet

A small package manager for vlyth's own Windows apps. An app comes as one signed `.vly` file, which
also installs without internet. It never needs administrator access.

> [!NOTE]
> This is being built in stages. So far there are packages, the catalog, everything in the terminal, and the
> window that opens a `.vly` file. An installer for VlyGet itself comes next.

```powershell
vlyget search dock
vlyget install driftglass             # or several at once, or a .vly file
vlyget update --all
vlyget rollback driftglass            # back to the version before
vlyget uninstall driftglass           # keeps its settings
```

[All commands, exit codes and JSON](docs/commands.md)

Or double-click a `.vly` file. A small window shows who signed it, what VlyGet will do and what the app
changes. Nothing is installed until you press the button.

## What a signature means

VlyGet only installs packages signed with a key that's built into it. That shows a package is from vlyth and
that nobody changed it. It doesn't show that an app is free of mistakes.

**This isn't Windows code signing.** The apps themselves usually don't have a certificate that Windows knows,
so SmartScreen, Smart App Control or antivirus can still warn about an app or block it. VlyGet doesn't
get around them, and never turns them off or adds exceptions.

## Documents

- [The `.vly` format](docs/format.md), with JSON Schemas for [the header](docs/schema/header.schema.json) and
  [`vlyget.json`](docs/schema/vlyget.schema.json), and [the catalog](docs/schema/catalog.schema.json)
- [Publishing a version, the catalog and the website](docs/publishing.md)
- [Apps that update themselves](docs/self-updating-apps.md)
- [Keys: creating, backing up, and what to do if one is lost or stolen](docs/keys.md)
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

| Crate | What it is |
|---|---|
| `vlyget-core` | All the logic. It never prints anything |
| `vlyget-cli` | `vlyget.exe`, and the launcher for terminal commands of apps |
| `vlyget-window` | `vlyget-window.exe`, the small window that opens a `.vly` file |
| `vlyget-publish` | For the developer: creates keys, signs packages and the catalog, and makes the website. It never uploads anything |

A build only installs something once there are keys in `crates/vlyget-core/trusted-keys.txt`. See [Keys](docs/keys.md).

## License

[MIT](LICENSE)
