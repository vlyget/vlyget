# The `.vly` format

Version 1. A `.vly` file is one signed app package. The format is simple and public on purpose:
nothing in it is encrypted or hidden.

## Layout

All numbers are little-endian. There's no padding.

| Offset | Bytes | What |
|---|---|---|
| 0 | 6 | `VLYPKG` in ASCII |
| 6 | 2 | Format version, `1` |
| 8 | 8 | Key ID: the first 8 bytes of the SHA-256 of the public key |
| 16 | 4 | Length of the header, *n*. 1 to 1,048,576 |
| 20 | *n* | Header: JSON in UTF-8 |
| 20 + *n* | 64 | Ed25519 signature over bytes 0 to 20 + *n* |
| 84 + *n* | | The files, one directly after the other, in the order of the header |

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
2. Find the public key with this ID among the **package** keys that are built in. There's no other
   way to trust one. The ID only says which key to try, and isn't proof of anything.
3. Check the signature over the exact bytes, with strict Ed25519 verification (`verify_strict`,
   which refuses weak keys and signatures that aren't in their only valid form).
4. Only now parse the JSON and check every rule below.
5. Check the total length of the file.

Before step 4 is done, nothing from the file may be shown as fact. That includes the app's name and icon.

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

The catalog uses the same signed start, with `VLYCAT` instead of `VLYPKG` and nothing after the
signature. Because the first bytes are signed too, a package can never pass for a catalog or the
other way round. The two kinds also have separate keys. The rest comes with stage 2.

## Why not something that exists?

A ZIP with a detached signature would need two files, or a signature inside the ZIP over the rest of
it. ZIP readers also disagree about odd files, for example ones with two directories. Here, everything
that decides what happens is in one signed block at the start, and there's one way to read it.
