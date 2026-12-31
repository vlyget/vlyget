//! What VlyGet installed, in `installed.json`, and the lock for changing it.

use crate::error::{Doing, Error, Kind, Result};
use crate::events::Observer;
use crate::github::Repo;
use crate::header::Header;
use crate::places::Places;
use crate::time::Time;
use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

pub const SCHEMA: u32 = 1;
const LOCK_TIME: Duration = Duration::from_secs(30);
const ERROR_SHARING_VIOLATION: i32 = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub schema: u32,
    /// The last change that was completed. See `transaction.rs`.
    #[serde(default)]
    pub change: String,
    /// Whether VlyGet put its commands folder on the PATH, so that it can take it off again.
    #[serde(default)]
    pub added_to_path: bool,
    pub apps: BTreeMap<String, App>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// What `current` leads to.
    pub active: Kept,
    pub previous: Option<Kept>,
    /// Whether `update` leaves it alone.
    #[serde(default)]
    pub pinned: bool,
    pub installed: Time,
    #[serde(default)]
    pub setup: Applied,
}

/// A version whose folder is on this PC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Also the name of its folder.
    pub version: Version,
    /// From the package. For one that updated itself, that was an older version.
    pub header: Header,
    /// Where its updates are. None if it was installed from a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Repo>,
    /// Of the `run` program, if the app updated itself to this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_itself: Option<String>,
}

impl Kept {
    /// What `run` should be.
    pub fn run_hash(&self) -> &str {
        self.updated_itself.as_deref().unwrap_or(&self.header.run_file().sha256)
    }
}

/// What VlyGet did outside its own folder for an app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    /// The file in the Start menu.
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub commands: BTreeMap<String, Command>,
}

/// The two files of a terminal command as VlyGet made them, to notice if something else changed one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    /// SHA-256 of the launcher.
    pub launcher: String,
    /// The program that it starts.
    pub target: String,
}

impl Default for Record {
    fn default() -> Self {
        Self { schema: SCHEMA, change: String::new(), added_to_path: false, apps: BTreeMap::new() }
    }
}

impl Record {
    pub fn read(places: &Places) -> Result<Self> {
        let path = places.record();
        let json = match std::fs::read(&path) {
            Ok(json) => json,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => {
                return Err(Error::failed(format!("Could not read {}: {error}", path.display()), "Try again."));
            }
        };
        Self::parse(&json).map_err(|problem| {
            Error::failed(
                format!("The record of installed apps, {}, {problem}.", path.display()),
                "Run: vlyget doctor --fix",
            )
        })
    }

    pub fn parse(json: &[u8]) -> std::result::Result<Self, String> {
        #[derive(Deserialize)]
        struct Only {
            schema: u32,
        }
        match serde_json::from_slice::<Only>(json) {
            Ok(Only { schema: SCHEMA }) => serde_json::from_slice(json).map_err(|error| format!("is damaged: {error}")),
            Ok(Only { schema }) => Err(format!("is from a newer VlyGet (schema {schema})")),
            Err(error) => Err(format!("is damaged: {error}")),
        }
    }

    pub fn write(&self, places: &Places) -> Result<()> {
        let path = places.record();
        let json = serde_json::to_vec_pretty(self).doing(|| "write the record of installed apps".into())?;
        write_file(&path, &json).doing(|| format!("write {}", path.display()))?;
        // For `doctor --fix`, in case something else damages it. VlyGet never leaves it half written.
        let _ = write_file(&path.with_extension("json.bak"), &json);
        Ok(())
    }

    pub fn app(&self, id: &str) -> Result<&App> {
        self.apps.get(id).ok_or_else(|| not_installed(id))
    }
}

pub fn not_installed(id: &str) -> Error {
    Error::new(
        Kind::NotFound,
        format!("VlyGet hasn't installed {id:?}."),
        "To see what it did install, run: vlyget list",
    )
}

/// Completely or not at all, also if the power goes out.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}.new", std::process::id()));
    let new = Path::new(&new);
    let write = || {
        let mut file = File::create(new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        retry(|| std::fs::rename(new, path))
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(new);
    })
}

/// Security software often looks at new files, and for a moment nobody else can touch them.
pub fn retry<T>(mut action: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let start = Instant::now();
    loop {
        match action() {
            Err(error)
                if matches!(error.raw_os_error(), Some(5 | ERROR_SHARING_VIOLATION))
                    && start.elapsed() < Duration::from_secs(2) =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Only one VlyGet at a time can have it. Windows lets go of it when the process ends, however it ends.
pub struct Lock {
    _file: File,
}

impl Lock {
    pub fn take(places: &Places, observer: &mut dyn Observer) -> Result<Self> {
        let path = places.lock();
        std::fs::create_dir_all(&places.root).doing(|| format!("create {}", places.root.display()))?;
        let start = Instant::now();
        let mut is_told = false;
        loop {
            match File::options().create(true).truncate(false).write(true).share_mode(0).open(&path) {
                Ok(file) => return Ok(Self { _file: file }),
                Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                    if start.elapsed() >= LOCK_TIME {
                        let what = "Another VlyGet is still changing something.";
                        return Err(Error::new(Kind::Busy, what, "Wait until it's done and try again."));
                    }
                    if !is_told {
                        observer.step("Waiting for another VlyGet");
                        is_told = true;
                    }
                    if !observer.carry_on() {
                        return Err(crate::package::cancelled());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => {
                    return Err(Error::failed(format!("Could not open {}: {error}", path.display()), "Try again."));
                }
            }
        }
    }
}
