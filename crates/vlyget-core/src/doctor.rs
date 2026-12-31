//! Looks for what's wrong with this installation, and repairs what's safe to repair.

use crate::app::{Actual, Status, VlyGet};
use crate::association;
use crate::catalog::Advice;
use crate::error::{Doing, Result};
use crate::events::Observer;
use crate::record::{Kept, Lock, Record, write_file};
use crate::setup;
use crate::transaction::{self, Transaction, exists, is_interrupted};
use crate::version::Version;
use crate::windows::junction;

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
                let has_folders =
                    std::fs::read_dir(self.places.root.join("apps")).is_ok_and(|mut apps| apps.next().is_some());
                if record.apps.is_empty() && has_folders {
                    let what = "There are apps in VlyGet's folder that aren't in its record.";
                    found.push(self.record_problem(what));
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

    fn backup(&self) -> Option<Record> {
        let backup = std::fs::read(self.places.record().with_extension("json.bak")).ok()?;
        Record::parse(&backup).ok().filter(|record| !record.apps.is_empty())
    }

    fn record_problem(&self, what: &str) -> Finding {
        let folder = self.places.root.join("apps");
        match self.backup() {
            Some(_) => fixable("record", format!("{what} There's a good copy.")),
            None => problem("record", what, format!("Install the apps in {} again.", folder.display())),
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
                    found.push(note(id, "Another program opens .vly files.", advice));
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
            let ids: Vec<String> =
                Record::read(&self.places).map(|record| record.apps.into_keys().collect()).unwrap_or_default();
            let needs_path = before.iter().any(|finding| finding.about == "path" && finding.can_fix);
            for id in ids {
                // After recovering, it may look different.
                let has = |finding: &Finding| finding.can_fix && finding.about == id;
                if (needs_path || self.examine().iter().any(has))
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
            Ok(record) => !record.apps.is_empty() || !exists(&self.places.root.join("apps")),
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

    /// Does everything outside of the app's own folder again. What isn't VlyGet's stays as it is.
    fn fix_setup(&self, id: &str, observer: &mut dyn Observer) -> Result<()> {
        observer.step(format!("Repairing {id}"));
        let mut record = Record::read(&self.places)?;
        let mut app = record.app(id)?.clone();
        let kept = as_it_is(&self.status_of(id, app.clone()));
        let mut txn = Transaction::start(&self.places, observer)?;
        let result = (|| {
            let folder = self.places.version(id, app.active.version);
            if folder.is_dir() {
                txn.junction(&self.places.current(id), &folder)?;
            }
            let plan = setup::plan(&self.places, &record, &app.active.header)?;
            app.setup = plan.apply(&self.places, &mut txn, &mut record, &kept, &app.setup)?;
            record.apps.insert(id.into(), app);
            txn.commit(&mut record)
        })();
        result.map_err(|error| txn.fail(error))
    }
}

/// With the version that's really there, for Windows' list of installed apps.
fn as_it_is(status: &Status) -> Kept {
    let active = &status.app.active;
    Kept { version: status.version().unwrap_or(active.version), ..active.clone() }
}
