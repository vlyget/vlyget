//! Looks for what's wrong with this installation, and repairs what's safe to repair.

use crate::app::{Actual, Status, VlyGet};
use crate::association;
use crate::catalog::Advice;
use crate::error::{Doing, Result};
use crate::events::Observer;
use crate::names::fold;
use crate::record::{App, Command, Kept, Lock, Record, write_file};
use crate::setup;
use crate::transaction::{self, Transaction, exists, is_interrupted};
use crate::version::Version;
use crate::windows::junction;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Something that isn't as it should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// What it's about: `record`, `catalog`, `path`, or the ID of an app, for example.
    pub about: String,
    pub what: String,
    /// What to do, if `--fix` can't.
    pub advice: String,
    pub can_fix: bool,
    /// Whether it matters. Otherwise it's only worth knowing.
    pub is_problem: bool,
}

fn problem(about: &str, what: impl Into<String>, advice: impl Into<String>) -> Finding {
    Finding { about: about.into(), what: what.into(), advice: advice.into(), can_fix: false, is_problem: true }
}

fn fixable(about: &str, what: impl Into<String>) -> Finding {
    Finding { can_fix: true, ..problem(about, what, "Run: vlyget doctor --fix") }
}

fn note(about: &str, what: impl Into<String>, advice: impl Into<String>) -> Finding {
    Finding { is_problem: false, ..problem(about, what, advice) }
}

impl VlyGet {
    /// Without changing anything.
    pub fn examine(&self) -> Vec<Finding> {
        let mut found = Vec::new();
        if self.trust.keys().is_empty() {
            found.push(problem(
                "keys",
                "This VlyGet was built without any keys, so it can't install anything.",
                "See docs/keys.md.",
            ));
        }
        if is_interrupted(&self.places) {
            found.push(fixable("changes", "A change was interrupted, or is still going on."));
        } else if exists(&self.places.work()) {
            found.push(fixable("changes", "There are leftovers of an earlier change."));
        }
        self.examine_catalog(&mut found);
        match Record::read(&self.places) {
            Ok(record) => {
                let unrecorded = self.unrecorded(&record);
                if record.apps.is_empty() && !unrecorded.is_empty() {
                    found.push(self.record_problem("There are apps in VlyGet's folder that aren't in its record."));
                } else {
                    for folder in unrecorded {
                        let what = format!("The app in {} isn't in VlyGet's record.", folder.display());
                        found.push(problem(
                            "record",
                            what,
                            "Move that folder away, and install the app again if you need it.",
                        ));
                    }
                }
                self.examine_path(&record, &mut found);
                for (id, app) in &record.apps {
                    self.examine_app(&record, &self.status_of(id, app.clone()), &mut found);
                }
            }
            Err(error) => found.push(self.record_problem(&error.what)),
        }
        found
    }

    /// The copy of the record, if it fits what's in the folders.
    fn backup(&self) -> Option<Record> {
        let backup = std::fs::read(self.places.record().with_extension("json.bak")).ok()?;
        let record = Record::parse(&backup).ok().filter(|record| !record.apps.is_empty())?;
        let is_there = |(id, app): (&String, &App)| self.places.version(id, app.active.version).is_dir();
        // In the middle of a change they can't fit. Undoing that starts from this record.
        let fits = self.unrecorded(&record).is_empty() && record.apps.iter().all(is_there);
        (fits || is_interrupted(&self.places)).then_some(record)
    }

    /// Folders of apps that the record doesn't have.
    fn unrecorded(&self, record: &Record) -> Vec<PathBuf> {
        let folders = std::fs::read_dir(self.places.root.join("apps")).into_iter().flatten().flatten();
        let is_unknown = |path: &PathBuf| {
            let id = path.file_name().unwrap_or_default().to_string_lossy();
            !record.apps.contains_key(&*id) && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
        };
        folders.map(|entry| entry.path()).filter(is_unknown).collect()
    }

    fn record_problem(&self, what: &str) -> Finding {
        match self.backup() {
            Some(_) => fixable("record", format!("{what} There's a good copy.")),
            None => {
                let folder = self.places.root.join("apps");
                problem("record", what, format!("Move {} away, and install your apps again.", folder.display()))
            }
        }
    }

    fn examine_catalog(&self, found: &mut Vec<Finding>) {
        match self.cached_catalog() {
            Ok(Some(cached)) if cached.catalog.is_expired() => {
                found.push(fixable("catalog", crate::online::expired(&cached.catalog)));
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                found.push(Finding { is_problem: false, ..fixable("catalog", "There's no catalog on this PC yet.") })
            }
            Err(error) => found.push(fixable("catalog", format!("The saved catalog can't be used. {}", error.what))),
        }
    }

    fn examine_path(&self, record: &Record, found: &mut Vec<Finding>) {
        let is_needed = record.apps.values().any(|app| !app.setup.commands.is_empty());
        match setup::is_on_path(&self.places) {
            Ok(false) if is_needed => {
                let folder = self.places.commands();
                found.push(fixable(
                    "path",
                    format!("{} isn't on your PATH, so terminals don't find its commands.", folder.display()),
                ));
            }
            Ok(_) => {}
            Err(error) => found.push(problem("path", error.what, error.next)),
        }
    }

    fn examine_app(&self, record: &Record, status: &Status, found: &mut Vec<Finding>) {
        let (id, app) = (&status.id, &status.app);
        let name = &app.active.header.name;
        let again = format!("Run: vlyget install {id} --repair");
        match status.actual {
            Actual::Changed => {
                found.push(problem(
                    id,
                    format!("The program of {name} was damaged or changed by something else."),
                    again,
                ));
            }
            Actual::Missing => found.push(problem(id, format!("The program of {name} is missing."), again)),
            // Its other files are as new as itself, so they can't be compared.
            Actual::UpdatedItself(_) => {}
            Actual::AsRecorded if app.active.updated_itself.is_some() => {}
            Actual::AsRecorded if !self.is_complete(id, &app.active) => {
                found.push(problem(id, format!("Some files of {name} are missing or damaged."), again));
            }
            Actual::AsRecorded => {}
        }
        if let Advice::Withdrawn { reason, instead } = &status.advice {
            let advice = match instead {
                Some(instead) if status.version() > Some(*instead) => {
                    format!("The newest good version is {instead}. To go back: vlyget install {id} --allow-older")
                }
                Some(instead) => format!("To get {instead}, which is good: vlyget install {id}"),
                None => "There's no good version at the moment.".into(),
            };
            found.push(problem(id, format!("{name} {} was withdrawn: {reason}", app.active.version), advice));
        }

        let (current, folder) = (self.places.current(id), self.places.version(id, app.active.version));
        match junction::target(&current) {
            Some(target) if target == folder => {}
            // An app whose folder is gone is already in the list.
            _ if !folder.is_dir() => {}
            None if exists(&current) => found.push(problem(
                id,
                format!("{} should lead to the active version, but is an ordinary file or folder.", current.display()),
                "Look at what's in there and move it away. Then run: vlyget doctor --fix",
            )),
            Some(target) if !self.is_our_junction(id) => found.push(problem(
                id,
                format!("{} leads to {}, and VlyGet didn't do that.", current.display(), target.display()),
                "If you don't need it, delete that link. Then run: vlyget doctor --fix",
            )),
            _ => {
                found.push(fixable(id, format!("{} doesn't lead to the active version of {name}.", current.display())))
            }
        }

        let kept = as_it_is(status);
        for (what, state) in setup::examine(&self.places, &kept, &app.setup) {
            match state {
                setup::State::Good => {}
                setup::State::Missing => {
                    found.push(fixable(id, format!("{what} of {name} is missing or out of date.")))
                }
                setup::State::Theirs => {
                    let advice =
                        "VlyGet leaves it alone. If you didn't do that, remove it and run: vlyget doctor --fix";
                    found.push(note(id, format!("{what} of {name} was changed by something else."), advice));
                }
            }
        }
        if association::belongs_to(&app.active.header) {
            match association::examine(&self.places) {
                setup::State::Good => {}
                setup::State::Missing => found.push(fixable(id, "Opening .vly files with VlyGet isn't set up.")),
                setup::State::Theirs => {
                    let advice = "To change that, right-click a .vly file and choose \"Open with\".";
                    found.push(note(id, "Something else decides how .vly files are opened.", advice));
                }
            }
        }

        for entry in std::fs::read_dir(self.places.app(id)).into_iter().flatten().flatten() {
            let version = entry.file_name().to_str().and_then(|name| name.parse::<Version>().ok());
            let is_known = |version| {
                record.apps[id].active.version == version
                    || app.previous.as_ref().is_some_and(|kept| kept.version == version)
            };
            if version.is_some_and(|version| !is_known(version)) {
                let what = format!("{} isn't a version that VlyGet knows about.", entry.path().display());
                found.push(note(id, what, "If you don't need it, you can delete it."));
            }
        }
    }

    /// Repairs what's safe to repair. Gives back what was repaired, and what's still wrong.
    pub fn fix(&self, observer: &mut dyn Observer) -> Result<(Vec<Finding>, Vec<Finding>)> {
        let before = self.examine();
        {
            let _lock = Lock::take(&self.places, observer)?;
            self.fix_record(observer)?;
            transaction::recover(&self.places, observer)?;
            // The record may only be complete since a moment ago.
            if self.examine().iter().any(|finding| finding.about == "path" && finding.can_fix)
                && let Err(error) =
                    self.change(observer, |_, txn, record| setup::repair_path(&self.places, txn, record))
            {
                observer.warn(format!("The PATH could not be repaired. {}", error.what));
            }
            let ids: Vec<String> =
                Record::read(&self.places).map(|record| record.apps.into_keys().collect()).unwrap_or_default();
            for id in ids {
                // After recovering, it may look different.
                let has = |finding: &Finding| finding.can_fix && finding.about == id;
                if self.examine().iter().any(has)
                    && let Err(error) = self.fix_setup(&id, observer)
                {
                    observer.warn(format!("{id} could not be repaired. {}", error.what));
                }
            }
        }
        if before.iter().any(|finding| finding.about == "catalog" && finding.can_fix)
            && let Err(error) = self.refresh(observer)
        {
            observer.warn(error.what);
        }
        let after = self.examine();
        Ok((before.into_iter().filter(|finding| !after.contains(finding)).collect(), after))
    }

    fn fix_record(&self, observer: &mut dyn Observer) -> Result<()> {
        let is_good = match Record::read(&self.places) {
            Ok(record) => !record.apps.is_empty() || self.unrecorded(&record).is_empty(),
            // One from a newer VlyGet isn't damaged.
            Err(error) if error.what.contains("newer VlyGet") => return Err(error),
            Err(_) => false,
        };
        let Some(backup) = self.backup().filter(|_| !is_good) else { return Ok(()) };
        observer.step("Bringing back the record of installed apps");
        let path = self.places.record();
        if path.exists() {
            let damaged = path.with_extension(format!("{}.damaged", transaction::new_name()));
            std::fs::rename(&path, damaged).doing(|| "put the damaged record aside".into())?;
        }
        let json = serde_json::to_vec_pretty(&backup).doing(|| "write the record of installed apps".into())?;
        write_file(&path, &json).doing(|| format!("write {}", path.display()))
    }

    fn change(
        &self,
        observer: &mut dyn Observer,
        action: impl FnOnce(&Self, &mut Transaction, &mut Record) -> Result<()>,
    ) -> Result<()> {
        let mut record = Record::read(&self.places)?;
        let mut txn = Transaction::start(&self.places, observer)?;
        let result = action(self, &mut txn, &mut record).and_then(|()| txn.commit(&mut record));
        result.map_err(|error| txn.fail(error))
    }

    /// Does everything outside of the app's own folder again. What isn't VlyGet's stays as it is, and doesn't
    /// stop the rest.
    fn fix_setup(&self, id: &str, observer: &mut dyn Observer) -> Result<()> {
        observer.step(format!("Repairing {id}"));
        self.change(observer, |this, txn, record| {
            let places = &this.places;
            let mut app = record.app(id)?.clone();
            let kept = as_it_is(&this.status_of(id, app.clone()));
            let folder = places.version(id, app.active.version);
            if folder.is_dir() && this.is_our_junction(id) {
                txn.junction(&places.current(id), &folder)?;
            }
            // These stay in the record, so that they can be repaired once the other thing is gone.
            let mut old = app.setup.clone();
            let theirs = |name: &String, command: &Command| !setup::is_our_command(places, name, command);
            let (taken, ours): (BTreeMap<_, _>, BTreeMap<_, _>) =
                old.commands.into_iter().partition(|(name, command)| theirs(name, command));
            old.commands = ours;
            let names: Vec<String> = taken.keys().cloned().collect();
            let plan = setup::plan_except(places, record, &app.active.header, &names)?;
            let shortcut = old.shortcut.take_if(|_| plan.shortcut.is_none());
            app.setup = plan.apply(places, txn, record, &kept, &old)?;
            app.setup.commands.extend(taken);
            app.setup.shortcut = app.setup.shortcut.or(shortcut);
            record.apps.insert(id.into(), app);
            Ok(())
        })
    }

    /// Whether `current` is missing, or leads to somewhere in VlyGet's own folder. Otherwise someone else made it.
    fn is_our_junction(&self, id: &str) -> bool {
        let current = self.places.current(id);
        match junction::target(&current) {
            Some(target) => {
                fold(&target.to_string_lossy()).starts_with(&(fold(&self.places.root.to_string_lossy()) + "\\"))
            }
            None => !exists(&current),
        }
    }
}

/// With the version that's really there, for Windows' list of installed apps.
fn as_it_is(status: &Status) -> Kept {
    let active = &status.app.active;
    Kept { version: status.version().unwrap_or(active.version), ..active.clone() }
}
