//! Installing, updating, repairing, rolling back and removing apps.
//!
//! It makes no difference where a package came from. All of it happens in a [`Transaction`].

use crate::app::{Actual, Status, VlyGet};
use crate::catalog::Advice;
use crate::error::{Error, Kind, Result};
use crate::events::Observer;
use crate::header::{Header, minimum_build};
use crate::names::fold;
use crate::package::{Package, hash_file};
use crate::places::{OWN_ID, own_repo};
use crate::record::{App, Kept, Lock, Record, not_installed};
use crate::setup::{self, windows_path};
use crate::time::Time;
use crate::transaction::{self, Transaction, exists, new_name};
use crate::version::Version;
use crate::windows::registry::{self, Hive};
use crate::windows::{process, system};
use std::path::{Path, PathBuf};
use std::time::Duration;

const END_TIME: Duration = Duration::from_secs(5);
const BEFORE_UNINSTALL_TIME: Duration = Duration::from_secs(30);
/// Left free on the disk.
const SPARE_SPACE: u64 = 50 << 20;

/// What the user has agreed to beyond the ordinary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// End the app if it doesn't close.
    pub force: bool,
    /// Replace a newer version, or one that can't be recognised.
    pub older: bool,
    /// Install again what's already there.
    pub repair: bool,
    /// Install next to a copy that isn't from VlyGet.
    pub keep_both: bool,
    /// Remove VlyGet itself although it installed other apps.
    pub keep_apps: bool,
}

/// What a package would mean for this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Situation {
    New,
    /// An older version is installed.
    Update(Version),
    Same,
    /// A newer version is installed.
    Older(Version),
    /// Something is installed, but not what VlyGet put there.
    Unknown,
}

/// A copy of the app that VlyGet didn't install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub version: Option<String>,
    pub place: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Look {
    pub situation: Situation,
    pub is_running: bool,
    pub is_damaged: bool,
    pub outside: Option<Outside>,
    pub catalog: Advice,
    /// Why this can't be the app that its ID says, and what to do.
    pub stranger: Option<(String, String)>,
    pub setup: setup::Plan,
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub version: Version,
    /// What was there before.
    pub from: Option<Version>,
    pub path_changed: bool,
    pub reopened: bool,
}

#[derive(Debug, Clone)]
pub struct Removed {
    pub name: String,
    pub version: Option<Version>,
    /// Folders that are still there, such as the app's settings.
    pub left: Vec<PathBuf>,
    pub purged: Vec<PathBuf>,
}

impl VlyGet {
    /// Without changing anything.
    pub fn look(&self, package: &Package) -> Result<Look> {
        self.look_with(&Record::read(&self.places)?, package)
    }

    fn look_with(&self, record: &Record, package: &Package) -> Result<Look> {
        let header = &package.header;
        let status = record.apps.get(&header.id).map(|app| self.status_of(&header.id, app.clone()));
        let situation = match &status {
            None => Situation::New,
            Some(status) => match status.version() {
                None => Situation::Unknown,
                Some(version) if version < header.version => Situation::Update(version),
                Some(version) if version > header.version => Situation::Older(version),
                Some(_) => Situation::Same,
            },
        };
        Ok(Look {
            is_running: status.as_ref().is_some_and(|status| status.is_running),
            is_damaged: status.as_ref().is_some_and(Status::is_damaged),
            outside: if situation == Situation::New { self.outside(header) } else { None },
            catalog: self.advice(&header.id, package.source.as_ref(), header.version),
            stranger: self.stranger(package, status.as_ref()),
            setup: setup::plan(&self.places, record, header)?,
            situation,
        })
    }

    /// Anyone can give an app any ID. So one from another repository can't take the place of an app that's
    /// installed or in the catalog.
    fn stranger(&self, package: &Package, installed: Option<&Status>) -> Option<(String, String)> {
        let (id, name, source) = (&package.header.id, &package.header.name, package.source.as_ref()?);
        if let Some(from) = installed.and_then(|status| status.app.active.source.as_ref()) {
            return (from != source).then(|| {
                (
                    format!("{name} is installed from {from}, and this one is from {source}."),
                    format!("If you want this one instead, first run: vlyget uninstall {id}"),
                )
            });
        }
        let catalog = self.cached_catalog().ok().flatten();
        let listed = catalog.as_ref().and_then(|catalog| catalog.app(id)).map(|app| app.repo.clone());
        let owner = if id == OWN_ID { Some(own_repo()) } else { listed };
        let owner = owner.filter(|owner| owner != source)?;
        Some((
            format!("This app from {source} calls itself {id:?}, and that's the ID of another app, from {owner}."),
            format!(
                "Don't install it unless you know why. Its developer has to choose another ID. The other one is: vlyget install {id}"
            ),
        ))
    }

    /// Looks for another copy in Windows' list of installed apps and where installers usually put them.
    fn outside(&self, header: &Header) -> Option<Outside> {
        let list = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
        let own = self.places.uninstall_keys();
        let mut lists = vec![(Hive::User, own.as_str())];
        if self.places.is_real {
            lists.extend([(Hive::Machine, list), (Hive::Machine32, list)]);
        }
        for (hive, list) in lists {
            for key in registry::subkeys(hive, list).unwrap_or_default() {
                let text = |name: &str| {
                    let value = registry::read_from(hive, &format!("{list}\\{key}"), name).ok().flatten();
                    value.and_then(|value| value.as_text()).filter(|text| !text.is_empty())
                };
                let is_other = !key.to_lowercase().starts_with("vlyget.");
                if is_other && text("DisplayName").is_some_and(|name| fold(&name) == fold(&header.name)) {
                    return Some(Outside { version: text("DisplayVersion"), place: text("InstallLocation") });
                }
            }
        }
        let folder = self.places.local.join("Programs").join(&header.name);
        let is_there = folder.join(windows_path(&header.run)).exists();
        is_there.then(|| Outside { version: None, place: Some(folder.to_string_lossy().into_owned()) })
    }

    /// Whether this may be installed, given what the user agreed to.
    fn check(&self, look: &Look, header: &Header, options: Options) -> Result<()> {
        if let Some((what, next)) = &look.stranger {
            return Err(Error::new(Kind::Conflict, what, next));
        }
        let name = &header.name;
        look.catalog.check(name, header.version)?;
        let conflict = |what: String, next: String| Err(Error::new(Kind::Conflict, what, next));
        check_pc(header)?;
        if let (Some(outside), false) = (&look.outside, options.keep_both) {
            let version = outside.version.as_ref().map_or(String::new(), |version| format!(" {version}"));
            let place = outside.place.as_ref().map_or(String::new(), |place| format!(", in {place}"));
            return conflict(
                format!("{name}{version} is already installed, but not by VlyGet{place}."),
                format!(
                    "Remove it in Windows' settings under Installed apps, and try again. Apps usually keep their settings.\n\
                     Or keep it and install a second copy next to it, with --keep-both. The two may get in each other's way.\n\
                     Or keep using the one you have. {name} then stays as it is."
                ),
            );
        }
        match look.situation {
            Situation::Same if look.is_damaged && !options.repair => conflict(
                format!("{name} {} is installed, but its files are damaged.", header.version),
                "To install it again, use --repair.".into(),
            ),
            Situation::Same if !options.repair => conflict(
                format!("{name} {} is already installed.", header.version),
                "To install it again, use --repair.".into(),
            ),
            Situation::Older(installed) if !options.older => conflict(
                format!("{name} {installed} is installed, which is newer than {}.", header.version),
                "To go back anyway, use --allow-older. Newer settings may not work in the older version.".into(),
            ),
            Situation::Unknown if !options.older && !options.repair => conflict(
                format!(
                    "The installed {name} was changed by something other than VlyGet, so its version isn't known. It may be newer."
                ),
                format!("To replace it with {} anyway, use --repair.", header.version),
            ),
            _ => Ok(()),
        }
    }

    /// Whether this would be allowed, with everything that would happen. For `--dry-run` and before asking.
    pub fn preview(&self, package: &Package, options: Options) -> Result<Look> {
        let look = self.look(package)?;
        self.check(&look, &package.header, options)?;
        Ok(look)
    }

    pub fn install(&self, package: &Package, options: Options, observer: &mut dyn Observer) -> Result<Installed> {
        let _lock = Lock::take(&self.places, observer)?;
        transaction::recover(&self.places, observer)?;
        let mut record = Record::read(&self.places)?;
        let header = &package.header;
        self.check(&self.look_with(&record, package)?, header, options)?;

        let mut txn = Transaction::start(&self.places, observer)?;
        let free = system::free_space(&txn.work).unwrap_or(u64::MAX);
        if free < header.size() + SPARE_SPACE {
            let needed = (header.size() + SPARE_SPACE) >> 20;
            return Err(Error::failed(
                format!("There isn't enough space on the disk. {} needs {needed} MB.", header.name),
                "Free some up and try again.",
            ));
        }
        let staged = stage(&mut txn, package)?;

        let old = record.apps.get(&header.id).cloned();
        let running = self.close_app(&mut txn, &header.id, old.as_ref(), options.force)?;
        let result = (|| {
            // It may have updated itself just before it closed.
            let look = self.look_with(&record, package)?;
            self.check(&look, header, options)?;
            let status = old.map(|app| self.status_of(&header.id, app));
            txn.observer.step(format!("Installing {} {}", header.name, header.version));
            self.put_in_place(&mut txn, &mut record, package, &staged, status.as_ref())?;
            Ok(status.and_then(|status| status.version()))
        })();
        let (from, reopened) = self.finish(txn, &mut record, result, &header.id, &running)?;
        let path_changed = setup::is_on_path(&self.places).unwrap_or(true) != running.path_before;
        Ok(Installed { version: header.version, from, path_changed, reopened })
    }

    /// Goes back to the version before this one.
    pub fn rollback(&self, id: &str, options: Options, observer: &mut dyn Observer) -> Result<Installed> {
        let _lock = Lock::take(&self.places, observer)?;
        transaction::recover(&self.places, observer)?;
        let mut record = Record::read(&self.places)?;
        let app = record.app(id)?.clone();
        // Before closing the app, in case there's nothing to go back to.
        self.rollback_target(&self.status_of(id, app.clone()))?;

        let mut txn = Transaction::start(&self.places, observer)?;
        let running = self.close_app(&mut txn, id, Some(&app), options.force)?;
        let result = (|| {
            let status = self.status_of(id, app);
            let target = self.rollback_target(&status)?;
            txn.observer.step(format!("Going back to {} {}", target.kept.header.name, target.kept.version));
            match &target.package {
                Some(package) => {
                    let staged = stage(&mut txn, package)?;
                    self.put_in_place(&mut txn, &mut record, package, &staged, Some(&status))?;
                }
                None => {
                    let version = target.kept.version;
                    txn.junction(&self.places.current(id), &self.places.version(id, version))?;
                    let active = &status.app.active;
                    let previous = self.as_it_is(&status).filter(|kept| kept.version != version);
                    match &previous {
                        Some(kept) if kept.version == active.version => {}
                        Some(kept) => txn.move_to(
                            &self.places.version(id, active.version),
                            &self.places.version(id, kept.version),
                        )?,
                        None => self.discard(&mut txn, id, active)?,
                    }
                    self.record_app(&mut txn, &mut record, target.kept.clone(), previous, Some(&status.app))?;
                }
            }
            Ok((target.kept.version, status.version()))
        })();
        let ((version, from), reopened) = self.finish(txn, &mut record, result, id, &running)?;
        Ok(Installed { version, from, path_changed: false, reopened })
    }

    /// What `rollback` would go back to.
    pub fn rollback_target(&self, status: &Status) -> Result<Target> {
        let target = self.find_rollback_target(status)?;
        let version = target.kept.version;
        self.advice(&status.id, target.kept.source.as_ref(), version).check(&target.kept.header.name, version)?;
        Ok(target)
    }

    fn find_rollback_target(&self, status: &Status) -> Result<Target> {
        let (id, app) = (&status.id, &status.app);
        let name = &app.active.header.name;
        let from_package = |kept: &Kept| {
            let package = self.open(&self.places.kept_package(id, kept.version)).ok()?;
            let is_it = package.header.id == *id && package.header.version == kept.version;
            is_it.then(|| Target { kept: Kept { updated_itself: None, ..kept.clone() }, package: Some(package) })
        };
        if let Actual::UpdatedItself(version) = status.actual
            && app.active.updated_itself.is_none()
        {
            return from_package(&app.active).ok_or_else(|| {
                let original = app.active.version;
                Error::new(
                    Kind::NotFound,
                    format!("{name} updated itself from {original} to {version}, and the package for {original} is no longer here."),
                    format!("Get {original} again and install it with --allow-older."),
                )
            });
        }
        let Some(previous) = &app.previous else {
            let what = format!("There's no earlier version of {name} on this PC.");
            return Err(Error::new(Kind::NotFound, what, "Get its .vly file and install it with --allow-older."));
        };
        if self.is_complete(id, previous) {
            return Ok(Target { kept: previous.clone(), package: None });
        }
        from_package(previous).ok_or_else(|| {
            let what = format!("The files of {name} {} are damaged, so VlyGet can't go back to it.", previous.version);
            Error::failed(what, "Get its .vly file and install it with --allow-older.")
        })
    }

    /// Whether every file is still the one that was installed.
    pub(crate) fn is_complete(&self, id: &str, kept: &Kept) -> bool {
        let folder = self.places.version(id, kept.version);
        kept.header.files.iter().all(|file| {
            let expected = if file.path == kept.header.run { kept.run_hash() } else { &file.sha256 };
            hash_file(&folder.join(windows_path(&file.path))).is_ok_and(|hash| hash == expected)
        })
    }

    /// The active version, with the version that it really is. Its folder may still have another name.
    fn as_it_is(&self, status: &Status) -> Option<Kept> {
        let active = &status.app.active;
        match status.actual {
            Actual::UpdatedItself(version) => {
                let program = self.places.version(&status.id, active.version).join(windows_path(&active.header.run));
                Some(Kept { version, updated_itself: hash_file(&program).ok(), ..active.clone() })
            }
            Actual::Missing => None,
            Actual::AsRecorded | Actual::Changed => Some(active.clone()),
        }
    }

    /// Moves the prepared version to its folder, and points `current` to it.
    fn put_in_place(
        &self,
        txn: &mut Transaction,
        record: &mut Record,
        package: &Package,
        staged: &Path,
        status: Option<&Status>,
    ) -> Result<()> {
        let header = &package.header;
        let (id, target) = (&header.id, header.version);
        let folder = |version| self.places.version(id, version);
        let mut previous = status.and_then(|status| status.app.previous.clone());

        // The version to go back to is what's really there now. If it updated itself, its folder has the wrong name.
        let old = status.map(|status| (&status.app.active, self.as_it_is(status)));
        let keep = old.as_ref().and_then(|(_, kept)| kept.clone()).filter(|kept| kept.version != target);
        let mut leave = |txn: &mut Transaction| -> Result<()> {
            let Some((active, _)) = &old else { return Ok(()) };
            match &keep {
                Some(keep) if keep.version == active.version => Ok(()),
                Some(keep) => {
                    if let Some(other) = previous.take_if(|previous| previous.version == keep.version) {
                        self.discard(txn, id, &other)?;
                    }
                    self.free_running(txn, id, &folder(active.version))?;
                    txn.move_to(&folder(active.version), &folder(keep.version))
                }
                None => self.discard(txn, id, active),
            }
        };
        // Usually the old version stays where it is until `current` leads to the new one.
        let is_in_the_way = old.as_ref().is_some_and(|(active, _)| active.version == target);
        if is_in_the_way {
            // Until the new one has its place, `current` leads to a second copy of it. So the app works at
            // every moment, even if the power goes out.
            let meanwhile = txn.work.join("meanwhile");
            package.unpack(&meanwhile, txn.observer)?;
            txn.junction(&self.places.current(id), &meanwhile)?;
            leave(txn)?;
        }
        if let Some(other) =
            status.and_then(|status| status.app.previous.as_ref()).filter(|other| other.version == target)
        {
            self.discard(txn, id, other)?;
        }
        // Whatever else is there isn't VlyGet's, and stops this.
        txn.move_to(staged, &folder(target))?;
        txn.junction(&self.places.current(id), &folder(target))?;
        if !is_in_the_way {
            leave(txn)?;
        }
        let kept_package = self.places.kept_package(id, target);
        if header.updates_itself() && package.path != kept_package {
            let copy = txn.work.join("package.vly");
            package.copy_to(&copy)?;
            txn.replace(&copy, &kept_package)?;
        }

        let previous = previous.filter(|previous| previous.version != target);
        let next = keep.or_else(|| previous.clone());
        if let Some(gone) = previous.filter(|gone| next.as_ref().is_none_or(|next| next.version != gone.version)) {
            self.discard(txn, id, &gone)?;
        }
        // A file doesn't change where the updates of an app are.
        let before = status.and_then(|status| status.app.active.source.clone());
        let own = || (id == OWN_ID).then(own_repo);
        let source = package.source.clone().or(before).or_else(own);
        let active = Kept { version: target, header: header.clone(), source, updated_itself: None };
        self.record_app(txn, record, active, next, status.map(|status| &status.app))
    }

    /// Does the setup for the version that's now active, and records it.
    fn record_app(
        &self,
        txn: &mut Transaction,
        record: &mut Record,
        active: Kept,
        previous: Option<Kept>,
        old: Option<&App>,
    ) -> Result<()> {
        let id = active.header.id.clone();
        for file in std::fs::read_dir(self.places.app(&id).join("packages")).into_iter().flatten().flatten() {
            let is_needed = |kept: &Kept| self.places.kept_package(&id, kept.version) == file.path();
            // An app that updated itself needs the package of the version it came from.
            if !is_needed(&active) && !previous.as_ref().is_some_and(is_needed) {
                txn.move_aside(&file.path())?;
            }
        }
        let plan = setup::plan(&self.places, record, &active.header)?;
        plan.warnings.iter().for_each(|warning| txn.observer.warn(warning));
        let before = old.map(|old| old.setup.clone()).unwrap_or_default();
        let setup = plan.apply(&self.places, txn, record, &active, &before)?;
        let pinned = old.is_some_and(|old| old.pinned);
        record.apps.insert(id, App { active, previous, pinned, installed: Time::now(), setup });
        Ok(())
    }

    /// Takes a version away. Files that weren't in its package are kept, because they may be the user's.
    fn discard(&self, txn: &mut Transaction, id: &str, kept: &Kept) -> Result<()> {
        let folder = self.places.version(id, kept.version);
        let extra = extra_files(&folder, &kept.header);
        if !extra.is_empty() {
            let home = self.places.kept_files(id);
            let mut home_for_it = home.join(kept.version.to_string());
            for count in 2.. {
                if !exists(&home_for_it) {
                    break;
                }
                home_for_it = home.join(format!("{}-{count}", kept.version));
            }
            for file in extra {
                txn.move_to(&folder.join(&file), &home_for_it.join(&file))?;
            }
            txn.observer.warn(format!(
                "{} had files that weren't from its package. They're now in {}.",
                kept.header.name,
                home_for_it.display()
            ));
        }
        self.free_running(txn, id, &folder)?;
        txn.move_aside(&folder).map(|_| ())
    }

    /// VlyGet's own programs may be running from a folder that has to go, and this can be one of them. Windows
    /// doesn't let a running program be deleted or its folder be moved, but the program itself can be moved out.
    fn free_running(&self, txn: &mut Transaction, id: &str, folder: &Path) -> Result<()> {
        if id != OWN_ID {
            return Ok(());
        }
        let mut done = Vec::new();
        for process in process::all_inside(folder) {
            let Some(name) = process.path.file_name().filter(|name| !done.contains(&name.to_os_string())) else {
                continue;
            };
            let aside = txn.work.join(format!("running-{}", new_name()));
            txn.move_to(&folder.join(name), &aside.join(name))?;
            done.push(name.to_os_string());
        }
        Ok(())
    }

    pub fn uninstall(&self, id: &str, purge: bool, options: Options, observer: &mut dyn Observer) -> Result<Removed> {
        let removed = self.uninstall_app(id, purge, options, observer)?;
        // Nobody else can have the lock while it's deleted: then this fails, and that VlyGet carries on.
        if id == OWN_ID && !self.places.record().exists() {
            let _ = std::fs::remove_file(self.places.lock());
            if std::fs::remove_dir(&self.places.root).is_err() && self.places.root.exists() {
                observer.warn(format!("Some files are still in {}.", self.places.root.display()));
            }
        }
        Ok(removed)
    }

    /// Other apps that would be left without a VlyGet to update or remove them.
    pub fn others(&self) -> Result<Vec<String>> {
        let record = Record::read(&self.places)?;
        Ok(record.apps.iter().filter(|(id, _)| *id != OWN_ID).map(|(_, app)| app.active.header.name.clone()).collect())
    }

    /// What's left after VlyGet's own package is gone. If other apps are still there, their record stays too, so
    /// that a VlyGet that's installed later knows them. The caller has the lock.
    fn remove_own_files(&self) {
        let places = &self.places;
        let is_last = self.others().is_ok_and(|others| others.is_empty());
        if is_last {
            let record = places.record();
            for file in [places.catalog(), places.releases(), record.with_extension("json.bak"), record] {
                let _ = std::fs::remove_file(file);
            }
            let _ = std::fs::remove_dir_all(places.downloads());
        }
        // Programs that are still running, such as this one. Outside of VlyGet's folder they aren't in the way.
        let away = std::env::temp_dir().join(format!("vlyget-removed-{}", new_name()));
        let mut folders = vec![places.work()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    folders.push(path);
                } else if std::fs::remove_file(&path).is_err() {
                    let _ = std::fs::create_dir_all(&away);
                    let _ = std::fs::rename(&path, away.join(new_name()).with_extension("exe"));
                }
            }
        }
        let _ = std::fs::remove_dir_all(places.work());
    }

    fn uninstall_app(&self, id: &str, purge: bool, options: Options, observer: &mut dyn Observer) -> Result<Removed> {
        let _lock = Lock::take(&self.places, observer)?;
        transaction::recover(&self.places, observer)?;
        let mut record = Record::read(&self.places)?;
        let app = record.apps.get(id).cloned().ok_or_else(|| not_installed(id))?;
        let header = app.active.header.clone();
        let others = self.others()?;
        if id == OWN_ID && !others.is_empty() && !options.keep_apps {
            return Err(Error::new(
                Kind::Conflict,
                format!("VlyGet still has other apps installed: {}.", others.join(", ")),
                "Uninstall those first. Or use --keep-apps to keep them. They then still work, but can't be updated or \
                 removed until VlyGet is installed again.",
            ));
        }
        let mut txn = Transaction::start(&self.places, observer)?;
        let running = self.close_app(&mut txn, id, Some(&app), options.force)?;
        let status = self.status_of(id, app);

        let result = (|| {
            if !header.before_uninstall.is_empty() && status.actual != Actual::Missing {
                txn.observer.step(format!("Letting {} clean up", header.name));
                let program = self.places.current(id).join(windows_path(&header.run));
                match process::run(&program, &header.before_uninstall, BEFORE_UNINSTALL_TIME) {
                    Ok(Some(0)) => {}
                    Ok(Some(code)) => {
                        txn.observer.warn(format!("{} reported problem {code} while cleaning up.", header.name))
                    }
                    Ok(None) => {
                        txn.observer.warn(format!("{} took too long to clean up, so it was stopped.", header.name))
                    }
                    Err(error) => txn.observer.warn(format!("{} could not clean up: {error}", header.name)),
                }
            }
            txn.observer.step(format!("Removing {}", header.name));
            if !purge {
                for kept in [Some(&status.app.active), status.app.previous.as_ref()].into_iter().flatten() {
                    self.discard(&mut txn, id, kept)?;
                }
            }
            // With `current` and the packages.
            self.free_running(&mut txn, id, &self.places.version(id, status.app.active.version))?;
            txn.move_aside(&self.places.app(id))?;
            setup::remove(&self.places, &mut txn, &mut record, id, &status.app.setup)?;
            record.apps.remove(id);
            let base = |is_roaming| if is_roaming { &self.places.roaming } else { &self.places.local };
            let folders = header.folders().into_iter().map(|folder| base(folder.is_roaming).join(folder.path));
            let folders = folders.chain([self.places.kept_files(id)]).filter(|folder| exists(folder));
            let folders: Vec<PathBuf> = folders.collect();
            if purge {
                // Part of the change, so that they're all deleted or all still there.
                folders.iter().try_for_each(|folder| txn.move_aside(folder).map(|_| ()))?;
            }
            Ok(folders)
        })();
        let (folders, _) = self.finish(txn, &mut record, result, id, &running)?;
        let (left, purged) = if purge { (Vec::new(), folders) } else { (folders, Vec::new()) };
        let removed = Removed { name: header.name.clone(), version: status.version(), left, purged };
        let _ = std::fs::remove_dir(self.places.root.join("kept"));
        self.warn_about_startup(id, &header.name, observer);
        if id == OWN_ID {
            self.remove_own_files();
        }
        Ok(removed)
    }

    /// VlyGet didn't make these, so it doesn't remove them either.
    fn warn_about_startup(&self, id: &str, name: &str, observer: &mut dyn Observer) {
        let folder = fold(&self.places.app(id).to_string_lossy()) + "\\";
        let entries = registry::values(&self.places.run_key()).ok().flatten().unwrap_or_default();
        for (entry, value) in entries {
            if value.as_text().is_some_and(|command| fold(&command).contains(&folder)) {
                observer.warn(format!(
                    "{name} had set itself to start at login, as \"{entry}\". That now does nothing. You can remove it in Task Manager under Startup apps."
                ));
            }
        }
    }

    /// Closes the app if it's running, with all of its processes.
    fn close_app(&self, txn: &mut Transaction, id: &str, app: Option<&App>, force: bool) -> Result<Running> {
        let path_before = setup::is_on_path(&self.places).unwrap_or(true);
        let mut running = Running { reopen: false, path_before };
        let folder = self.places.app(id);
        let (Some(app), all) = (app, process::inside(&folder)) else { return Ok(running) };
        // VlyGet doesn't have to close to be changed.
        if all.is_empty() || id == OWN_ID {
            return Ok(running);
        }
        let header = &app.active.header;
        let program = fold(&windows_path(&header.run));
        let is_app = |process: &process::Process| {
            let first = process.arguments.split_whitespace().next().unwrap_or_default().trim_matches('"');
            fold(&process.path.to_string_lossy()).ends_with(&format!("\\{program}"))
                && !header.helper_args.iter().any(|helper| helper == first)
        };
        running.reopen = all.iter().any(is_app);
        txn.observer.step(format!("Closing {}", header.name));
        let mut is_cancelled = false;
        let mut left = process::close(&folder, self.close_time, &mut || {
            is_cancelled = !txn.observer.carry_on();
            !is_cancelled
        });
        if is_cancelled {
            if running.reopen && !left.iter().any(is_app) {
                let _ = process::start(&self.places.current(id).join(windows_path(&header.run)), &[]);
            }
            return Err(crate::package::cancelled());
        }
        if !left.is_empty() && force {
            left = process::end(&folder, END_TIME);
        }
        if left.is_empty() {
            return Ok(running);
        }
        let list: Vec<String> = left.iter().map(|process| process.pid.to_string()).collect();
        Err(Error::new(
            Kind::AppRunning,
            format!(
                "{} is still running (process {}). It was asked to close, but didn't.",
                header.name,
                list.join(", ")
            ),
            "Close it yourself and try again. Or use --force to end it, which can lose what you haven't saved in it.",
        )
        .with_changed("Its files weren't changed, but some of its windows may have closed."))
    }

    /// Completes a change or undoes it, and opens the app again if it was open.
    fn finish<T>(
        &self,
        mut txn: Transaction,
        record: &mut Record,
        result: Result<T>,
        id: &str,
        running: &Running,
    ) -> Result<(T, bool)> {
        let result = match result {
            Ok(value) => match txn.commit(record) {
                Ok(()) => Ok(value),
                Err(error) => Err(txn.fail(error)),
            },
            Err(error) => Err(txn.fail(error)),
        };
        // What an install that failed may have made. These only go if they're empty.
        for folder in [
            self.places.app(id).join("packages"),
            self.places.app(id),
            self.places.root.join("apps"),
            self.places.commands(),
        ] {
            let _ = std::fs::remove_dir(folder);
        }
        let mut reopened = false;
        if running.reopen
            && let Ok(Some(app)) = Record::read(&self.places).map(|record| record.apps.get(id).cloned())
        {
            let program = self.places.current(id).join(windows_path(&app.active.header.run));
            reopened = process::start(&program, &[]).is_ok();
        }
        if self.places.is_real
            && result.is_ok()
            && setup::is_on_path(&self.places).unwrap_or(true) != running.path_before
        {
            system::environment_changed();
        }
        if self.places.is_real && result.is_ok() && id == OWN_ID {
            system::file_types_changed();
        }
        result.map(|value| (value, reopened))
    }
}

/// Whether this PC can run it at all.
pub fn check_pc(header: &Header) -> Result<()> {
    let name = &header.name;
    let conflict = |what: String, next: String| Err(Error::new(Kind::Conflict, what, next));
    if !system::can_run(header.arch) {
        return conflict(format!("{name} {} is for PCs with an ARM processor.", header.version), String::new());
    }
    let needed = minimum_build(&header.min_windows).unwrap_or(u32::MAX);
    if system::build() < needed {
        return conflict(
            format!("{name} {} needs Windows {} or newer.", header.version, header.min_windows),
            "Update Windows first.".into(),
        );
    }
    Ok(())
}

pub struct Target {
    pub kept: Kept,
    /// To unpack it from again. None if its folder is still fine.
    package: Option<Package>,
}

struct Running {
    reopen: bool,
    path_before: bool,
}

fn stage(txn: &mut Transaction, package: &Package) -> Result<PathBuf> {
    txn.observer.step(format!("Checking and unpacking {} {}", package.header.name, package.header.version));
    let staged = txn.work.join("new");
    package.unpack(&staged, txn.observer)?;
    Ok(staged)
}

/// Files in the folder of a version that weren't in its package.
fn extra_files(folder: &Path, header: &Header) -> Vec<PathBuf> {
    let known: Vec<String> = header.files.iter().map(|file| fold(&windows_path(&file.path))).collect();
    let run = fold(&windows_path(&header.run));
    let stem = run.strip_suffix(".EXE").unwrap_or(&run);
    let is_known = |path: &Path| {
        let path = fold(&path.to_string_lossy());
        // What an app's own updater leaves of the version before.
        let rest = path.strip_prefix(stem).and_then(|rest| rest.strip_suffix(".EXE"));
        let is_updaters =
            header.updates_itself() && rest.is_some_and(|rest| rest.starts_with(".OLD") || rest == ".NEW");
        known.contains(&path) || is_updaters
    };
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(inner) = folders.pop() {
        for entry in std::fs::read_dir(folder.join(&inner)).into_iter().flatten().flatten() {
            let path = inner.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                _ if !is_known(&path) => found.push(path),
                _ => {}
            }
        }
    }
    found
}
