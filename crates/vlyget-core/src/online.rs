//! Getting the catalog and packages, and remembering the last good catalog.

use crate::app::VlyGet;
use crate::catalog::{Advice, Catalog, Listed, Release};
use crate::envelope::{LARGEST_CATALOG, START};
use crate::error::{Doing, Error, Kind, Result};
use crate::events::{Event, Observer};
use crate::package::{Package, hash};
use crate::record::{Lock, write_file};
use crate::time::{DAY, Time};
use crate::transaction::new_name;
use crate::version::Version;
use crate::windows::http;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// How old the catalog can be before `search`, `install` and `update` get it again.
const FRESH: i64 = 6 * 60 * 60;

/// What's remembered next to the catalog, also if the catalog itself is deleted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    serial: u64,
    sha256: String,
    /// When it was last downloaded.
    fetched: Option<Time>,
}

/// The catalog on this PC.
#[derive(Debug, Clone)]
pub struct Cached {
    pub catalog: Catalog,
    fetched: Option<Time>,
}

impl Cached {
    fn is_fresh(&self) -> bool {
        let age = self.fetched.map(|fetched| Time::now().0 - fetched.0);
        age.is_some_and(|age| (0..FRESH).contains(&age)) && !self.catalog.is_expired()
    }
}

/// A package that's deleted again when this is dropped.
#[derive(Debug)]
pub struct Download {
    /// Declared first, because an open file can't be deleted.
    pub package: Package,
    _file: Temporary,
}

#[derive(Debug)]
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl VlyGet {
    /// Without going online. None if there isn't one yet.
    pub fn cached_catalog(&self) -> Result<Option<Cached>> {
        let path = self.places.catalog();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(Error::failed(format!("Could not read {}: {error}", path.display()), "Try again."));
            }
        };
        let catalog = Catalog::open(&bytes, &self.trust)?;
        let state = self.catalog_state();
        // If saving the last one was interrupted, this is still the one before it.
        let fetched = state.fetched.filter(|_| state.serial == catalog.serial);
        Ok(Some(Cached { catalog, fetched }))
    }

    fn catalog_state(&self) -> State {
        let json = std::fs::read(self.places.catalog_state()).unwrap_or_default();
        serde_json::from_slice(&json).unwrap_or_default()
    }

    /// Downloads the catalog, and accepts it if it's signed and not older than the last one.
    pub fn refresh(&self, observer: &mut dyn Observer) -> Result<Cached> {
        observer.step("Getting the catalog");
        let mut bytes = Vec::new();
        let most = (LARGEST_CATALOG + START + 64) as u64;
        http::get(&self.places.catalog_url, most, &mut bytes, &mut |_| observer.carry_on())?;
        self.accept(&bytes, observer)
    }

    fn accept(&self, bytes: &[u8], observer: &mut dyn Observer) -> Result<Cached> {
        let catalog = Catalog::open(bytes, &self.trust)?;
        let sha256 = hash(bytes).doing(|| "check the catalog".into())?;
        let _lock = Lock::take(&self.places, observer)?;
        let state = self.catalog_state();
        // Either can be missing or damaged, so the other one counts too.
        let last = self.cached_catalog().ok().flatten().map_or(0, |cached| cached.catalog.serial).max(state.serial);
        let refused = |what: String| {
            Err(Error::new(
                Kind::Untrusted,
                what,
                "Someone may be hiding newer or withdrawn versions from you, or the server is behind. Try again later.",
            ))
        };
        if catalog.serial < last {
            return refused(format!(
                "The catalog is older than the last one: number {} instead of at least {last}.",
                catalog.serial
            ));
        }
        if catalog.serial == state.serial && sha256 != state.sha256 {
            return refused(format!("There are two different catalogs with number {last}."));
        }
        let state = State { serial: catalog.serial, sha256, fetched: Some(Time::now()) };
        let json = serde_json::to_vec(&state).doing(|| "write down the catalog's number".into())?;
        // The number first, so that being interrupted in between never allows an older one.
        write_file(&self.places.catalog_state(), &json)
            .and_then(|()| write_file(&self.places.catalog(), bytes))
            .doing(|| "save the catalog".into())?;
        Ok(Cached { catalog, fetched: state.fetched })
    }

    /// A catalog that's recent, or the last good one with a warning if that can't be had.
    pub fn recent_catalog(&self, observer: &mut dyn Observer) -> Result<Catalog> {
        let cached = self.cached_catalog().unwrap_or_else(|error| {
            observer.warn(format!("The saved catalog can't be used. {}", error.what));
            None
        });
        let cached = match cached {
            Some(cached) if cached.is_fresh() => return Ok(cached.catalog),
            cached => cached,
        };
        let catalog = match (self.refresh(observer), cached) {
            (Ok(new), _) => new.catalog,
            (Err(error), _) if error.kind == Kind::Cancelled => return Err(error),
            (Err(error), Some(cached)) => {
                observer.warn(format!("{} Using the last good catalog instead.", error.what));
                cached.catalog
            }
            (Err(error), None) => return Err(error),
        };
        if catalog.is_expired() {
            observer.warn(expired(&catalog));
        }
        Ok(catalog)
    }

    /// For when only the saved catalog was used. What it says still counts, but there may be more.
    pub fn expiry_warning(&self) -> Option<String> {
        let cached = self.cached_catalog().ok().flatten()?;
        cached.catalog.is_expired().then(|| expired(&cached.catalog))
    }

    /// What the saved catalog says about a version. It never goes online, and never fails.
    pub fn advice(&self, id: &str, version: Version) -> Advice {
        match self.cached_catalog() {
            Ok(Some(cached)) => Advice::about(&cached.catalog, id, version),
            Ok(None) => Advice::Unchecked("there's no catalog on this PC yet".into()),
            Err(_) => Advice::Unchecked("the saved catalog can't be used".into()),
        }
    }

    /// Gets a package. It has to be what the catalog says **and** be signed itself.
    pub fn download(&self, app: &Listed, release: &Release, observer: &mut dyn Observer) -> Result<Download> {
        // Before downloading anything.
        if let Some(reason) = &release.withdrawn {
            Advice::Withdrawn { reason: reason.clone(), instead: app.latest }.check(&app.name, release.version)?;
        }
        let folder = self.places.downloads();
        std::fs::create_dir_all(&folder).doing(|| format!("create {}", folder.display()))?;
        self.remove_old_downloads();
        observer.step(format!("Downloading {} {}", app.name, release.version));
        let path = folder.join(format!("{}-{}-{}.vly", app.id, release.version, new_name()));
        let temporary = Temporary(path.clone());
        {
            let file = File::options().write(true).create_new(true).share_mode(0).open(&path);
            let mut file = file.doing(|| format!("create {}", path.display()))?;
            let total = release.size;
            http::get(&release.url, total, &mut file, &mut |done| {
                observer.event(Event::Progress { done, total });
                observer.carry_on()
            })?;
        }
        let differs =
            |what: &str| Error::untrusted(format!("The download of {} {} {what}.", app.name, release.version));
        // Opened once, and kept open, so both checks are about the same file.
        let package = self.open(&path)?;
        if package.size != release.size || package.sha256()? != release.sha256 {
            return Err(differs("isn't the file that's in the catalog"));
        }
        if package.header.id != app.id || package.header.version != release.version {
            return Err(differs("is another app or version"));
        }
        Ok(Download { package, _file: temporary })
    }

    /// What a VlyGet that was stopped left behind. Another one could be using a recent file.
    fn remove_old_downloads(&self) {
        for entry in std::fs::read_dir(self.places.downloads()).into_iter().flatten().flatten() {
            let changed = entry.metadata().and_then(|data| data.modified()).ok();
            let age = changed.and_then(|changed| changed.elapsed().ok());
            if age.is_some_and(|age| age > Duration::from_secs(DAY as u64)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

pub fn expired(catalog: &Catalog) -> String {
    let day = catalog.expires.day();
    format!("The catalog expired on {day}. VlyGet can't confirm which versions are the newest or were withdrawn.")
}
