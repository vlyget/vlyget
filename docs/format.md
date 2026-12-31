# The `.vly` format

Version 1. A `.vly` file is one app package. The format is simple and public on purpose:
nothing in it is encrypted or hidden, and anyone can make one. It isn't signed, so it doesn't show who made it.

## Layout

All numbers are little-endian. There's no padding.

| Offset | Bytes | What |
|---|---|---|
| 0 | 6 | `VLYPKG` in ASCII |
| 6 | 2 | Format version, `1` |
| 8 | 4 | Length of the header, *n*. 1 to 1,048,576 |
| 12 | 32 | SHA-256 of the header |
| 44 | *n* | Header: JSON in UTF-8 |
| 44 + *n* | | The files, one directly after the other, in the order of the header |

Each file is a single [zstd](https://facebook.github.io/zstd/) frame without a dictionary. Its window
is at most 8 MB, which is what compression levels up to 19 use. The header has the size of each
frame, so the length of the whole `.vly` is known. A file that's shorter or longer is refused.

## Header

[`schema/header.schema.json`](schema/header.schema.json) describes every field. It is
[`vlyget.json`](schema/vlyget.schema.json) with two differences: `files` has the path, size, packed
size and SHA-256 of each file, and pictures are files in the folder `.vlyget`, which is VlyGet's own.

```json
{
  "schema": 1,
  "id": "driftglass",
  "version": "0.5.2",
  "files": [
    { "path": ".vlyget/icon.png", "size": 5012, "packed": 4980, "sha256": "…" },
    { "path": "driftglass.exe", "size": 1475072, "packed": 604306, "sha256": "…" }
  ],
  "run": "driftglass.exe",
  "look": { "icon": ".vlyget/icon.png", "accent": "#8450a0", "banner": null }
}
```

(Shortened. A real header has all required fields.)

A field that VlyGet doesn't know makes the package invalid. Anything new gets a new `schema` number.

## Reading one

In this order, and stopping at the first problem:

1. Check the magic, the format version and the header length.
2. Check the SHA-256 of the header. This finds damage. Someone who changes a file on purpose can also change this.
3. Parse the JSON and check every rule below.
4. Check the total length of the file.

Each file is then unpacked into a new temporary folder. Unpacking stops as soon as there's more than
the header says. The size, the SHA-256 and that the frame used all of its bytes are checked before
any file is moved into place or run. The `.vly` stays open, and can't be replaced meanwhile.

If Windows marked the `.vly` as a download, the unpacked files get the same mark. Otherwise unpacking
would hide from SmartScreen where they came from.

## Rules

| What | Limit |
|---|---|
| Header | 1 MB |
| Files | 1 to 4096 |
| One file, packed or unpacked | 1 GB |
| All files together | 2 GB |
| Path | 150 UTF-16 units |
| Icon and banner | 1 MB each, PNG |

A path is refused if:

- it's absolute, has a drive letter or a `\`, or has a part that's empty, `.` or `..`
- it has a `:` (alternate data streams), another character that Windows doesn't allow, or a control character
- a part starts with a space, or ends with a space or a `.`, which Windows would silently drop
- a part is a reserved name, with or without an extension: `CON`, `PRN`, `AUX`, `NUL`, `CLOCK$`, `CONIN$`,
  `CONOUT$`, `COM0` to `COM9` and `LPT0` to `LPT9`, also with superscript digits
- it's the same as another one apart from capitals, or is a file where another path needs a folder

Text that's shown can't have control characters, or invisible ones that reorder or hide other text.

## The catalog

[`catalog.json`](../catalog.json) lists the apps that were approved. Each name leads to a repository on GitHub.
[`schema/catalog.schema.json`](schema/catalog.schema.json) describes every field.

```json
{
  "schema": 1,
  "apps": [
    {
      "id": "driftglass",
      "name": "Driftglass",
      "description": "Docks, Start menu and quick settings for Windows 11",
      "repo": "https://github.com/driftglass-tb/driftglass",
      "keywords": ["dock", "taskbar"],
      "blockedVersions": { "0.6.1": "Settings can get lost" }
    }
  ]
}
```

- **It has no versions and no checksums of them.** Those are in the releases of the repository.
- **`blocked`** has the reason why nobody should have an app at all, and **`blockedVersions`** those for single versions.
- **Unknown fields are ignored**, unlike in packages. Otherwise adding one would cut off older VlyGets. A change
  that old versions must not ignore gets a new `schema` number.
- **If anything in it is wrong, VlyGet doesn't use it**, and keeps the last good one.

## Releases on GitHub

VlyGet asks GitHub for the newest 50 releases of a repository. A release counts if:

- it's neither a draft nor a pre-release
- its tag is a version such as `v1.2.3` or `1.2.3`
- exactly one of its files ends with `.vly`

The newest is the one with the highest version. A download has to have the size and SHA-256 that GitHub says, the
version of the release, and the ID that the catalog has for that repository. GitHub works out the SHA-256 when a file is
uploaded, so this finds damaged downloads, but not a bad file that a developer or a thief of their account uploaded.

## Why not something that exists?

ZIP readers disagree about odd files, for example ones with two directories. Here, everything that decides what
happens is in one block at the start, and there's one way to read it.
