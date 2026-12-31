//! What VlyGet knows about the apps on this PC.

use crate::error::Result;
use crate::events::Observer;
use crate::package::{Package, hash_file};
use crate::places::Places;
use crate::record::{App, Lock, Record};
use crate::setup::windows_path;
use crate::transaction;
use crate::trust::Trust;
use crate::version::Version;
use crate::windows::{process, system};
use std::path::Path;
use std::time::Duration;

/// The start of everything: where things are, and whom to trust.
#[derive(Debug, Clone)]
pub struct VlyGet {
    pub places: Places,
    pub trust: Trust,
    /// How long an app gets to close.
    pub close_time: Duration,
}

/// What's really in the folder of the active version. See docs/self-updating-apps.md.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actual {
    AsRecorded,
    UpdatedItself(Version),
    /// The program isn't the one that was installed, and its version isn't known.
    Changed,
    Missing,
}

/// An installed app as it is now.
#[derive(Debug, Clone)]
pub struct Status {
    pub id: String,
    pub app: App,
    pub actual: Actual,
    pub is_running: bool,
}

impl Status {
    /// None if that can't be known, because the app can update itself and this isn't a version we know.
    pub fn version(&self) -> Option<Version> {
        match self.actual {
            Actual::UpdatedItself(version) => Some(version),
            Actual::Changed if self.app.active.header.updates_itself() => None,
            _ => Some(self.app.active.version),
        }
    }

    pub fn is_damaged(&self) -> bool {
        matches!(self.actual, Actual::Changed | Actual::Missing)
    }
}

impl VlyGet {
    pub fn new(places: Places) -> Self {
        Self { places, trust: Trust::built_in(), close_time: Duration::from_secs(15) }
    }

    /// Puts right what an interrupted VlyGet left, if there's anything. For before looking at what to change.
    pub fn recover(&self, observer: &mut dyn Observer) -> Result<()> {
        if !transaction::is_interrupted(&self.places) {
            return Ok(());
        }
        let _lock = Lock::take(&self.places, observer)?;
        transaction::recover(&self.places, observer)
    }

    /// Checks who signed it before anything in it is used.
    pub fn open(&self, path: &Path) -> Result<Package> {
        Package::open(path, &self.trust)
    }

    pub fn list(&self) -> Result<Vec<Status>> {
        let record = Record::read(&self.places)?;
        Ok(record.apps.into_iter().map(|(id, app)| self.status_of(&id, app)).collect())
    }

    pub fn status(&self, id: &str) -> Result<Status> {
        let record = Record::read(&self.places)?;
        Ok(self.status_of(id, record.app(id)?.clone()))
    }

    pub(crate) fn status_of(&self, id: &str, app: App) -> Status {
        let actual = self.actual(id, &app);
        let is_running = !process::inside(&self.places.app(id)).is_empty();
        Status { id: id.into(), app, actual, is_running }
    }

    pub(crate) fn actual(&self, id: &str, app: &App) -> Actual {
        let folder = self.places.version(id, app.active.version);
        let program = folder.join(windows_path(&app.active.header.run));
        match hash_file(&program) {
            Ok(hash) if hash == app.active.run_hash() => Actual::AsRecorded,
            Ok(_) if app.active.header.updates_itself() => {
                system::program_version(&program).map_or(Actual::Changed, Actual::UpdatedItself)
            }
            Ok(_) => Actual::Changed,
            Err(_) => Actual::Missing,
        }
    }
}
