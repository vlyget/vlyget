//! Getting the catalog, the releases of an app, and packages.

use crate::app::VlyGet;
use crate::catalog::{self, Advice, Catalog, Listed, newest_good};
use crate::error::{Doing, Error, Kind, Result};
use crate::events::{Event, Observer};
use crate::github::{Release, Repo, read_releases};
use crate::package::Package;
use crate::places::OWN_ID;
use crate::record::{Record, write_file};
use crate::time::DAY;
use crate::transaction::new_name;
use crate::version::Version;
use crate::windows::http;
use std::collections::BTreeMap;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// How old the catalog can be before `search`, `install` and `update` get it again.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// Of GitHub's answer about 50 releases, which has all of their notes.
const LARGEST_ANSWER: u64 = 16 << 20;

/// By the address of the repository, in lowercase.
type Seen = BTreeMap<String, Vec<Release>>;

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
    pub fn cached_catalog(&self) -> Result<Option<Catalog>> {
        let path = self.places.catalog();
        match std::fs::read(&path) {
            Ok(bytes) => Catalog::read(&bytes).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::failed(format!("Could not read {}: {error}", path.display()), "Try again.")),
        }
    }

    pub fn refresh(&self, observer: &mut dyn Observer) -> Result<Catalog> {
        observer.step("Getting the catalog");
        let mut bytes = Vec::new();
        http::get(&self.places.catalog_url, catalog::LARGEST, &mut bytes, &mut |_| observer.carry_on())?;
        let catalog = Catalog::read(&bytes)?;
        write_file(&self.places.catalog(), &bytes).doing(|| "save the catalog".into())?;
        Ok(catalog)
    }

    /// A catalog that's recent, or the last good one with a warning if that can't be had.
    pub fn recent_catalog(&self, observer: &mut dyn Observer) -> Result<Catalog> {
        let cached = self.cached_catalog().unwrap_or_else(|error| {
            observer.warn(format!("The saved catalog can't be used. {}", error.what));
            None
        });
        let saved = std::fs::metadata(self.places.catalog()).and_then(|data| data.modified()).ok();
        // A time in the future has no age, and doesn't count.
        let is_fresh = saved.and_then(|saved| saved.elapsed().ok()).is_some_and(|age| age < FRESH);
        let cached = match cached {
            Some(cached) if is_fresh => return Ok(cached),
            cached => cached,
        };
        match (self.refresh(observer), cached) {
            (Err(error), Some(cached)) if error.kind != Kind::Cancelled => {
                observer.warn(format!("{} Using the last good catalog instead.", error.what));
                Ok(cached)
            }
            (result, _) => result,
        }
    }

    /// For what doesn't need the catalog, but should hear if something in it is blocked.
    pub fn catalog_if_possible(&self, observer: &mut dyn Observer) -> Result<Option<Catalog>> {
        match self.recent_catalog(observer) {
            Ok(catalog) => Ok(Some(catalog)),
            Err(error) if error.kind == Kind::Cancelled => Err(error),
            Err(error) => {
                observer.warn(format!("{} So VlyGet doesn't know which apps are approved or blocked.", error.what));
                Ok(None)
            }
        }
    }

    fn seen(&self) -> Seen {
        let json = std::fs::read(self.places.releases()).unwrap_or_default();
        serde_json::from_slice(&json).unwrap_or_default()
    }

    /// What GitHub said the last time. Empty if it was never asked.
    pub fn known_releases(&self, repo: &Repo) -> Vec<Release> {
        self.seen().remove(&repo.to_string().to_lowercase()).unwrap_or_default()
    }

    /// Asks GitHub which versions there are.
    pub fn releases(&self, repo: &Repo, observer: &mut dyn Observer) -> Result<Vec<Release>> {
        observer.step(format!("Looking for releases on {repo}"));
        let url = format!("{}/repos/{}/{}/releases?per_page=50", self.places.github, repo.owner, repo.name);
        let mut answer = Vec::new();
        let network = |what: String, next: &str| Err(Error::new(Kind::Network, what, next));
        match http::fetch(&url, LARGEST_ANSWER, &mut answer, &mut |_| observer.carry_on())? {
            200 => {}
            404 => {
                let next = "Check the address. A private repository can't be used either.";
                return Err(Error::new(Kind::NotFound, format!("There's no public repository at {repo}."), next));
            }
            403 | 429 => {
                let what = format!("GitHub doesn't answer about {repo} at the moment.");
                return network(what, "It only allows 60 questions an hour from one place. Try again in an hour.");
            }
            status => return network(format!("GitHub answered {status} about {repo}."), "Try again later."),
        }
        let releases = read_releases(&answer)?;
        // Only what's still needed, so that it doesn't grow forever.
        let record = Record::read(&self.places).unwrap_or_default();
        let needed: Vec<String> =
            record.apps.iter().filter_map(|(id, app)| self.source(id, app.active.source.as_ref())).map(key).collect();
        let mut seen = self.seen();
        seen.retain(|repo, _| needed.contains(repo));
        seen.insert(key(repo.clone()), releases.clone());
        // It's only to show later what's newer, so it doesn't matter if that fails.
        let _ = write_file(&self.places.releases(), &serde_json::to_vec(&seen).unwrap_or_default());
        Ok(releases)
    }

    /// Where the updates of an app are. An app from a file only has some if the catalog has its name.
    pub fn source(&self, id: &str, recorded: Option<&Repo>) -> Option<Repo> {
        if id == OWN_ID {
            return Some(crate::places::own_repo());
        }
        let listed = || Some(self.cached_catalog().ok().flatten()?.app(id)?.repo.clone());
        recorded.cloned().or_else(listed)
    }

    /// What's known about a version, without going online. It never fails.
    pub fn advice(&self, id: &str, source: Option<&Repo>, version: Version) -> Advice {
        let catalog = self.cached_catalog();
        let listed = catalog.as_ref().ok().and_then(Option::as_ref).and_then(|catalog| catalog.about(id, source));
        let releases = self.source(id, source).map(|repo| self.known_releases(&repo)).unwrap_or_default();
        match (Advice::about(listed, &releases, version), &catalog) {
            (Advice::NotListed | Advice::Newest, Ok(None)) => {
                Advice::Unchecked("there's no catalog on this PC yet".into())
            }
            (Advice::NotListed | Advice::Newest, Err(_)) => Advice::Unchecked("the saved catalog can't be used".into()),
            (advice, _) => advice,
        }
    }

    /// Whether it comes from where the catalog says. For a file nobody can know that.
    pub fn is_approved(&self, id: &str, source: Option<&Repo>) -> bool {
        let is_it = |app: &Listed| app.id == id && Some(&app.repo) == source && app.blocked.is_none();
        self.cached_catalog().ok().flatten().is_some_and(|catalog| catalog.app(id).is_some_and(is_it))
    }

    /// The release to install: this version, or the newest good one.
    pub fn choose<'a>(&self, repo: &Repo, releases: &'a [Release], wanted: Option<Version>) -> Result<&'a Release> {
        let catalog = self.cached_catalog().ok().flatten();
        let listed = catalog.as_ref().and_then(|catalog| catalog.about("", Some(repo)));
        let name = listed.map_or(repo.name.as_str(), |app| &app.name);
        if let Some(app) = listed.filter(|app| app.blocked.is_some()) {
            // It's about all of them, so the version doesn't matter.
            Advice::about(Some(app), releases, Version(0, 0, 0)).check(name, Version(0, 0, 0))?;
        }
        if releases.is_empty() {
            let what = format!("{repo} has no release with a .vly file in it.");
            let next = "Only apps that are packed for VlyGet can be installed. Their developer has to do that.";
            return Err(Error::new(Kind::NotFound, what, next));
        }
        let Some(wanted) = wanted else {
            return newest_good(listed, releases).ok_or_else(|| {
                Error::new(Kind::Blocked, format!("Every version of {name} is blocked."), "Try again later.")
            });
        };
        let release = releases.iter().find(|release| release.version == wanted).ok_or_else(|| {
            let all: Vec<String> = releases.iter().map(|release| release.version.to_string()).collect();
            Error::new(
                Kind::NotFound,
                format!("{name} has no version {wanted}."),
                format!("It has {}.", all.join(", ")),
            )
        })?;
        Advice::about(listed, releases, wanted).check(name, wanted)?;
        Ok(release)
    }

    /// Gets a package. It has to be the file that GitHub has, and the version that the release says.
    pub fn download(&self, repo: &Repo, release: &Release, observer: &mut dyn Observer) -> Result<Download> {
        let folder = self.places.downloads();
        std::fs::create_dir_all(&folder).doing(|| format!("create {}", folder.display()))?;
        self.remove_old_downloads();
        let (name, version) = (&repo.name, release.version);
        observer.step(format!("Downloading {name} {version}"));
        let path = folder.join(format!("{version}-{}.vly", new_name()));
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
        let differs = |what: &str| Err(Error::damaged(format!("The download of {name} {version} {what}.")));
        // Opened once, and kept open, so all checks are about the same file.
        let mut package = Package::open(&path)?;
        let is_same_hash = |expected: &String| package.sha256().map(|sha256| sha256 == *expected);
        if package.size != release.size || !release.sha256.as_ref().map_or(Ok(true), is_same_hash)? {
            return differs("isn't the file that's on GitHub");
        }
        if package.header.version != version {
            return differs(&format!("has version {} in it", package.header.version));
        }
        let catalog = self.cached_catalog().ok().flatten();
        if let Some(app) = catalog.as_ref().and_then(|catalog| catalog.about("", Some(repo)))
            && app.id != package.header.id
        {
            return differs(&format!("is another app, {:?}, than the catalog says", package.header.id));
        }
        if !self.is_approved(&package.header.id, Some(repo)) {
            package.mark_as_download(&release.url);
        }
        package.source = Some(repo.clone());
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

fn key(repo: Repo) -> String {
    repo.to_string().to_lowercase()
}
