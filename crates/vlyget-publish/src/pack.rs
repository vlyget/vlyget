//! Turns an app's folder and its `vlyget.json` into a signed package.

use crate::key::Key;
use std::path::{Path, PathBuf};
use vlyget_core::header::{FileEntry, Header, LARGEST_FILE, LARGEST_PICTURE, LARGEST_TOTAL, Look, Manifest, is_own};
use vlyget_core::names::{OWN_FOLDER, check_path};
use vlyget_core::setup::windows_path;
use vlyget_core::windows::system::program_version;
use vlyget_core::{Error, Kind, Result, Version, package};

pub struct Prepared {
    pub header: Header,
    files: Vec<Vec<u8>>,
    pub warnings: Vec<String>,
}

fn usage(what: String, next: &str) -> Error {
    Error::new(Kind::Usage, what, next)
}

/// Reads and packs everything. `folder` has the files of the app, and pictures are next to the manifest.
pub fn prepare(folder: &Path, manifest_path: &Path, version: Option<Version>) -> Result<Prepared> {
    let json = std::fs::read(manifest_path).map_err(|error| {
        let what = format!("Could not read {}: {error}", manifest_path.display());
        Error::new(Kind::NotFound, what, "Use --manifest to say where vlyget.json is.")
    })?;
    let manifest = Manifest::read(&json, version)?;
    let mut warnings = Vec::new();

    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    let beside = manifest_path.parent().unwrap_or(Path::new("."));
    let mut picture = |name: &str, path: &Option<String>| -> Result<Option<String>> {
        let Some(path) = path else { return Ok(None) };
        check_path(path).map_err(|problem| {
            usage(format!("The {name} can't be used: {problem}."), "Use a path like assets/icon.png.")
        })?;
        let source = beside.join(windows_path(path));
        check_picture(name, &source)?;
        let inside = format!("{OWN_FOLDER}/{name}.png");
        sources.push((inside.clone(), source));
        Ok(Some(inside))
    };
    let look = Look {
        icon: picture("icon", &manifest.look.icon)?,
        banner: picture("banner", &manifest.look.banner)?,
        accent: manifest.look.accent.clone(),
    };
    for path in &manifest.files {
        let plain = path.trim_end_matches('/');
        check_path(plain)
            .map_err(|problem| usage(format!("\"files\" can't be used: {problem}."), "Correct vlyget.json."))?;
        if is_own(plain) {
            return Err(usage(
                format!("{OWN_FOLDER} is VlyGet's own folder, so {path} can't be in there."),
                "Rename it.",
            ));
        }
        let source = folder.join(windows_path(plain));
        if path.ends_with('/') {
            add_folder(plain, &source, &mut sources)?
        } else {
            sources.push((plain.into(), source))
        }
    }

    let (mut entries, mut files, mut total) = (Vec::new(), Vec::new(), 0);
    for (path, source) in &sources {
        let failed = |error: std::io::Error| {
            Error::new(
                Kind::NotFound,
                format!("Could not read {}: {error}", source.display()),
                "Build the app first, or correct \"files\" in vlyget.json.",
            )
        };
        let size = std::fs::metadata(source).map_err(failed)?.len();
        total += size;
        if size > LARGEST_FILE || total > LARGEST_TOTAL {
            return Err(usage(
                format!("{path} makes the package too large."),
                "A file can be 1 GB, and all of them together 2 GB.",
            ));
        }
        let bytes = std::fs::read(source).map_err(failed)?;
        let packed = package::pack(&bytes).map_err(failed)?;
        let sha256 = package::hash(&bytes[..]).map_err(failed)?;
        entries.push(FileEntry { path: path.clone(), size: bytes.len() as u64, packed: packed.len() as u64, sha256 });
        files.push(packed);
    }

    let program = folder.join(windows_path(&manifest.run));
    let own_version = program_version(&program);
    if own_version != Some(manifest.version) {
        let says = own_version
            .map_or("doesn't say which version it is".into(), |version| format!("says that it's version {version}"));
        let what = format!("{} {says}, and this package would be {}.", manifest.run, manifest.version);
        if manifest.updates == vlyget_core::header::Updates::Itself {
            return Err(usage(
                what,
                "VlyGet needs that to notice when an app updated itself. Give the program a version resource with the same version.",
            ));
        }
        warnings.push(what);
    }
    if manifest.look.icon.is_none() {
        warnings.push("It has no icon.".into());
    }

    let header = Header {
        schema: manifest.schema,
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        description: manifest.description,
        license: manifest.license,
        homepage: manifest.homepage,
        files: entries,
        run: manifest.run,
        arch: manifest.arch,
        min_windows: manifest.min_windows,
        shortcut: manifest.shortcut,
        updates: manifest.updates,
        before_uninstall: manifest.before_uninstall,
        helper_args: manifest.helper_args,
        data_folders: manifest.data_folders,
        changes: manifest.changes,
        look,
        setup: manifest.setup,
    };
    Ok(Prepared { header, files, warnings })
}

impl Prepared {
    pub fn sign(&self, key: &Key) -> Result<Vec<u8>> {
        package::write(&self.header, &self.files, &key.public, |bytes| key.sign(bytes))
    }
}

/// Everything in it, in the same order every time.
fn add_folder(inside: &str, folder: &Path, all: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let failed = |error: std::io::Error| {
        Error::new(
            Kind::NotFound,
            format!("Could not read {}: {error}", folder.display()),
            "Correct \"files\" in vlyget.json.",
        )
    };
    let mut entries =
        std::fs::read_dir(folder).and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>()).map_err(failed)?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| usage(format!("{name:?} has characters that can't be in a package."), "Rename it."))?;
        let (inside, kind) = (format!("{inside}/{name}"), entry.file_type().map_err(failed)?);
        check_path(&inside).map_err(|problem| usage(format!("A file can't be used: {problem}."), "Rename it."))?;
        if kind.is_symlink() {
            return Err(usage(
                format!("{} is a link to somewhere else.", entry.path().display()),
                "Use the real file or folder.",
            ));
        } else if kind.is_dir() {
            add_folder(&inside, &entry.path(), all)?;
        } else {
            all.push((inside, entry.path()));
        }
    }
    Ok(())
}

/// A PNG that isn't too large.
fn check_picture(name: &str, path: &Path) -> Result<()> {
    let bytes = std::fs::read(path).map_err(|error| {
        Error::new(
            Kind::NotFound,
            format!("Could not read the {name} {}: {error}", path.display()),
            "Correct \"look\" in vlyget.json.",
        )
    })?;
    let number =
        |at: usize| bytes.get(at..at + 4).map(|bytes| u32::from_be_bytes(bytes.try_into().expect("that's 4 bytes")));
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR");
    let is_fine = |size: Option<u32>| size.is_some_and(|size| (1..=2048).contains(&size));
    if !is_png || !is_fine(number(16)) || !is_fine(number(20)) || bytes.len() as u64 > LARGEST_PICTURE {
        return Err(usage(
            format!("The {name} {} has to be a PNG of at most 2048 by 2048 pixels and 1 MB.", path.display()),
            "Convert it.",
        ));
    }
    if name == "icon" && number(16) != number(20) {
        return Err(usage(
            format!("The icon {} isn't square.", path.display()),
            "Use one that is, for example 256 by 256.",
        ));
    }
    Ok(())
}
