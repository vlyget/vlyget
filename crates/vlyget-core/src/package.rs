//! Opening, unpacking and writing `.vly` files. docs/format.md has the format.

use crate::envelope::{self, hex};
use crate::error::{Doing, Error, Kind, Result};
use crate::events::{Event, Observer};
use crate::github::Repo;
use crate::header::Header;
use crate::transaction;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

/// Of the memory that unpacking can ask for, as a power of 2. 8 MB is what zstd's levels up to 19 use.
const LARGEST_WINDOW: u32 = 23;
/// Windows puts where a file came from in this stream.
const ZONE: &str = ":Zone.Identifier";

/// A package whose header is good. Its files are only checked when they're unpacked.
#[derive(Debug)]
pub struct Package {
    pub header: Header,
    pub path: PathBuf,
    /// Of the `.vly`.
    pub size: u64,
    /// The repository that it was downloaded from. A file could be from anywhere.
    pub source: Option<Repo>,
    /// Stays open so that nothing can replace what was checked.
    file: File,
    /// Where the files start.
    start: u64,
    zone: Option<Vec<u8>>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path).map_err(|error| {
            let kind = if error.kind() == std::io::ErrorKind::NotFound { Kind::NotFound } else { Kind::Failed };
            Error::new(kind, format!("Could not open {}: {error}", path.display()), "Check the path and try again.")
        })?;
        let size = file.metadata().doing(|| format!("read {}", path.display()))?.len();
        let (json, start) = envelope::open(&mut file)?;
        let header = Header::read(&json)?;
        let expected = start + header.files.iter().map(|file| file.packed).sum::<u64>();
        if size != expected {
            return Err(Error::damaged(if size < expected {
                "The end of this package is missing. The download may have stopped early."
            } else {
                "There's something after the end of this package that doesn't belong to it."
            }));
        }
        let zone = std::fs::read(with_suffix(path, ZONE)).ok().filter(|zone| zone.len() <= 4096);
        Ok(Self { header, path: path.into(), size, source: None, file, start, zone })
    }

    /// Lets Windows check its programs like those of any other download.
    pub fn mark_as_download(&mut self, url: &str) {
        self.zone.get_or_insert_with(|| format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={url}\r\n").into_bytes());
    }

    /// Of the whole `.vly`.
    pub fn sha256(&self) -> Result<String> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0)).and_then(|_| hash(file)).doing(|| format!("read {}", self.path.display()))
    }

    /// Copies the `.vly` itself.
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        let mut file = &self.file;
        let mut copy = || {
            file.seek(SeekFrom::Start(0))?;
            let mut to = File::create_new(path)?;
            std::io::copy(&mut file, &mut to)?;
            to.sync_all()?;
            drop(to);
            // So that going back to it later is no way around SmartScreen.
            self.zone.as_ref().map_or(Ok(()), |zone| std::fs::write(with_suffix(path, ZONE), zone))
        };
        copy().doing(|| format!("write {}", path.display()))
    }

    /// Unpacks into a folder that doesn't exist yet or is empty, for someone who wants to look at the files.
    pub fn unpack_for_user(&self, folder: &Path, observer: &mut dyn Observer) -> Result<()> {
        let folder = std::path::absolute(folder).doing(|| format!("use {}", folder.display()))?;
        let is_there = transaction::exists(&folder);
        if is_there && !std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_none()) {
            let what = format!("{} already exists and isn't an empty folder.", folder.display());
            return Err(Error::new(Kind::Conflict, what, "Choose another folder."));
        }
        // Next to it, so that a package with something wrong in it leaves nothing.
        let name = format!("{}.{}", folder.file_name().unwrap_or_default().to_string_lossy(), transaction::new_name());
        let new = folder.with_file_name(name);
        let result = self.unpack(&new, observer).and_then(|()| {
            let publish = || {
                if is_there {
                    std::fs::remove_dir(&folder)?; // only works while it's empty
                }
                transaction::retry(|| std::fs::rename(&new, &folder)).inspect_err(|_| {
                    if is_there {
                        let _ = std::fs::create_dir(&folder);
                    }
                })
            };
            publish().doing(|| format!("create {}", folder.display()))
        });
        if result.is_err() {
            let _ = transaction::remove(&new);
        }
        result
    }

    /// Unpacks everything into a new folder and checks each file. If one is wrong, the folder can't
    /// be used, and the caller removes it.
    pub fn unpack(&self, folder: &Path, observer: &mut dyn Observer) -> Result<()> {
        std::fs::create_dir_all(folder).doing(|| format!("create {}", folder.display()))?;
        let total = self.header.size();
        let (mut done, mut at) = (0, self.start);
        for entry in &self.header.files {
            if !observer.carry_on() {
                return Err(cancelled());
            }
            let path = folder.join(entry.path.replace('/', "\\"));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).doing(|| format!("create {}", parent.display()))?;
            }
            // It fails if the file exists, so nothing gets written over.
            let mut to = File::create_new(&path).doing(|| format!("create {}", path.display()))?;
            self.unpack_one(entry, at, &mut to, &mut |bytes| {
                done += bytes;
                observer.event(Event::Progress { done, total });
            })?;
            to.sync_all().doing(|| format!("write {}", path.display()))?;
            drop(to);
            if let Some(zone) = &self.zone {
                // Without this, unpacking a download would hide from SmartScreen where it came from.
                std::fs::write(with_suffix(&path, ZONE), zone).doing(|| format!("mark {}", path.display()))?;
            }
            at += entry.packed;
        }
        Ok(())
    }

    /// Checks every file, without putting them anywhere.
    pub fn check(&self) -> Result<()> {
        self.check_while(&mut || true)
    }

    /// The same, for as long as `carry_on` says so.
    pub fn check_while(&self, carry_on: &mut dyn FnMut() -> bool) -> Result<()> {
        /// Takes everything, and stops with an error when it's cancelled.
        struct Sink<'a>(&'a mut dyn FnMut() -> bool, bool);
        impl Write for Sink<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.1 = self.1 || !(self.0)();
                if self.1 { Err(std::io::Error::other("cancelled")) } else { Ok(bytes.len()) }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut sink = Sink(carry_on, false);
        let mut at = self.start;
        for entry in &self.header.files {
            let result = self.unpack_one(entry, at, &mut sink, &mut |_| {});
            if sink.1 {
                return Err(cancelled());
            }
            result?;
            at += entry.packed;
        }
        // It may have been cancelled after the last byte.
        if (sink.0)() { Ok(()) } else { Err(cancelled()) }
    }

    /// One file in memory, such as the icon. For small ones.
    pub fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let mut at = self.start;
        for entry in &self.header.files {
            if entry.path == path {
                let mut bytes = Vec::new();
                self.unpack_one(entry, at, &mut bytes, &mut |_| {})?;
                return Ok(bytes);
            }
            at += entry.packed;
        }
        Err(Error::failed(format!("{path} isn't in this package."), ""))
    }

    fn unpack_one(
        &self,
        entry: &crate::header::FileEntry,
        at: u64,
        to: &mut impl Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let damaged = || Error::damaged(format!("{} in this package is damaged.", entry.path));
        let mut file = &self.file;
        file.seek(SeekFrom::Start(at)).doing(|| format!("read {}", self.path.display()))?;
        let mut packed = file.take(entry.packed);
        let mut decoder = zstd::Decoder::new(&mut packed).map_err(|_| damaged())?.single_frame();
        decoder.window_log_max(LARGEST_WINDOW).map_err(|_| damaged())?;
        let mut hasher = Sha256::new();
        let (mut size, mut buffer) = (0, vec![0; 64 << 10]);
        loop {
            let count = decoder.read(&mut buffer).map_err(|_| damaged())?;
            if count == 0 {
                break;
            }
            size += count as u64;
            // Stops here however much more it would unpack to.
            if size > entry.size {
                return Err(damaged());
            }
            hasher.update(&buffer[..count]);
            to.write_all(&buffer[..count]).doing(|| format!("write {}", entry.path))?;
            progress(count as u64);
        }
        // Whatever it didn't need for that file has to be nothing.
        let is_all = decoder.finish().buffer().is_empty() && packed.limit() == 0;
        if !is_all || size != entry.size || hex(&hasher.finalize()) != entry.sha256 {
            return Err(damaged());
        }
        Ok(())
    }
}

pub fn cancelled() -> Error {
    Error::new(Kind::Cancelled, "It was cancelled.", "")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

pub fn hash(mut from: impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 << 10];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(hex(&hasher.finalize())),
            count => hasher.update(&buffer[..count]),
        }
    }
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    hash(File::open(path)?)
}

/// Compresses one file for a package.
pub fn pack(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    zstd::bulk::compress(bytes, 19)
}

/// Puts a package together. `files` are already packed, in the order of the header.
pub fn write(header: &Header, files: &[Vec<u8>]) -> Result<Vec<u8>> {
    let json = serde_json::to_vec(header).doing(|| "write the header".into())?;
    if json.len() > envelope::LARGEST_HEADER {
        return Err(Error::failed("The header would be too large.", "Use fewer files."));
    }
    // Whatever VlyGet would refuse shouldn't be made.
    Header::read(&json)?;
    let mut bytes = envelope::seal(&json);
    files.iter().for_each(|file| bytes.extend_from_slice(file));
    Ok(bytes)
}
