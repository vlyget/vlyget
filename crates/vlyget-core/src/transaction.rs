//! Changes that happen completely or not at all.
//!
//! Before each step, how to undo it is written to `pending.json`. If a step fails, everything before
//! it is undone. If VlyGet itself is stopped, the next one that changes something undoes it first.
//! Writing the record is what completes a change: it has the change's name in it, so a leftover
//! `pending.json` of a completed change is recognised and only cleaned up.

use crate::error::{Doing, Error, Result};
use crate::events::Observer;
use crate::places::Places;
pub use crate::record::retry;
use crate::record::{Record, write_file};
use crate::windows::junction;
use crate::windows::registry::{self, Value};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How to undo one step. Doing it twice, or for a step that didn't happen, changes nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "undo", rename_all = "camelCase")]
enum Undo {
    /// A new folder, for something that was then moved into it.
    RemoveEmpty {
        path: PathBuf,
    },
    /// Something that was moved. Nothing was at `to` before.
    MoveBack {
        from: PathBuf,
        to: PathBuf,
    },
    Junction {
        path: PathBuf,
        target: Option<PathBuf>,
    },
    Value {
        key: String,
        name: String,
        value: Option<Value>,
    },
    Key {
        key: String,
        values: Option<Vec<(String, Value)>>,
    },
}

impl Undo {
    fn run(&self) -> std::io::Result<()> {
        match self {
            Undo::RemoveEmpty { path } => {
                let _ = std::fs::remove_dir(path); // only works if it's empty
                Ok(())
            }
            Undo::MoveBack { from, to } => {
                if exists(from) && !exists(to) {
                    retry(|| std::fs::rename(from, to))
                } else {
                    Ok(())
                }
            }
            Undo::Junction { path, target: Some(target) } => junction::set_anyway(path, target),
            Undo::Junction { path, target: None } => junction::remove(path),
            Undo::Value { key, name, value: Some(value) } => registry::write(key, name, value),
            Undo::Value { key, name, value: None } => registry::delete_value(key, name),
            Undo::Key { key, values: None } => registry::delete_key(key),
            Undo::Key { key, values: Some(old) } => {
                for (name, _) in registry::values(key)?.unwrap_or_default() {
                    if !old.iter().any(|(old, _)| *old == name) {
                        registry::delete_value(key, &name)?;
                    }
                }
                old.iter().try_for_each(|(name, value)| registry::write(key, name, value))
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    change: String,
    undo: Vec<Undo>,
}

/// Also true for a junction that leads nowhere.
pub fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// A file or a whole folder. It never follows a junction or link to what's behind it.
pub fn remove(path: &Path) -> std::io::Result<()> {
    let Ok(data) = std::fs::symlink_metadata(path) else { return Ok(()) };
    retry(|| {
        if data.file_type().is_symlink() {
            std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))
        } else if data.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        }
    })
}

/// A name that hasn't been used before.
pub fn new_name() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{:x}-{:x}-{:x}", time.as_nanos(), std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))
}

pub struct Transaction<'a> {
    places: &'a Places,
    journal: Journal,
    /// For what's being prepared and what was moved aside. On the same drive as everything else.
    pub work: PathBuf,
    pub observer: &'a mut dyn Observer,
    is_done: bool,
    #[cfg(feature = "test-hooks")]
    steps: u32,
}

impl<'a> Transaction<'a> {
    /// The caller has the lock.
    pub fn start(places: &'a Places, observer: &'a mut dyn Observer) -> Result<Self> {
        let change = new_name();
        let work = places.work().join(&change);
        std::fs::create_dir_all(&work).doing(|| format!("create {}", work.display()))?;
        Ok(Self {
            places,
            journal: Journal { change, undo: Vec::new() },
            work,
            observer,
            is_done: false,
            #[cfg(feature = "test-hooks")]
            steps: 0,
        })
    }

    fn step(
        &mut self,
        undo: Undo,
        what: impl FnOnce() -> String,
        action: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<()> {
        self.steps(vec![undo], what, action)
    }

    fn steps(
        &mut self,
        undo: Vec<Undo>,
        what: impl FnOnce() -> String,
        action: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<()> {
        if !self.observer.carry_on() {
            return Err(crate::package::cancelled());
        }
        self.crash_for_a_test();
        self.journal.undo.extend(undo);
        let json = serde_json::to_vec(&self.journal).doing(|| "write down the next step".into())?;
        write_file(&self.places.journal(), &json).doing(|| "write down the next step".into())?;
        self.crash_for_a_test();
        action().doing(what)
    }

    /// Ends the process in the middle of things, as if the power went out.
    fn crash_for_a_test(&mut self) {
        #[cfg(feature = "test-hooks")]
        if let Some(at) = std::env::var("VLYGET_TEST_CRASH").ok().and_then(|at| at.parse::<u32>().ok()) {
            self.steps += 1;
            if self.steps == at {
                std::process::exit(99);
            }
        }
    }

    /// Moves something to where nothing is yet.
    pub fn move_to(&mut self, from: &Path, to: &Path) -> Result<()> {
        if exists(to) {
            return Err(Error::failed(format!("{} is in the way.", to.display()), "Move it away and try again."));
        }
        let folder = to.parent().unwrap_or(to);
        let new =
            folder.ancestors().take_while(|folder| !exists(folder)).map(|path| Undo::RemoveEmpty { path: path.into() });
        let mut undo: Vec<Undo> = new.collect();
        undo.reverse(); // the innermost is undone first
        undo.push(Undo::MoveBack { from: to.into(), to: from.into() });
        self.steps(
            undo,
            || format!("move {} to {}", from.display(), to.display()),
            || {
                std::fs::create_dir_all(folder)?;
                retry(|| std::fs::rename(from, to))
            },
        )
    }

    /// Takes something away. It's only deleted once the whole change is complete. Gives back where it is.
    pub fn move_aside(&mut self, path: &Path) -> Result<Option<PathBuf>> {
        if !exists(path) {
            return Ok(None);
        }
        let aside = self.work.join(format!("old-{}", self.journal.undo.len()));
        self.move_to(path, &aside)?;
        Ok(Some(aside))
    }

    /// Moves a prepared file or folder into place, and what was there aside.
    pub fn replace(&mut self, new: &Path, path: &Path) -> Result<Option<PathBuf>> {
        let old = self.move_aside(path)?;
        self.move_to(new, path)?;
        Ok(old)
    }

    pub fn write_file(&mut self, path: &Path, bytes: &[u8]) -> Result<()> {
        let new = self.work.join(format!("new-{}", self.journal.undo.len()));
        std::fs::write(&new, bytes).doing(|| format!("write {}", new.display()))?;
        self.replace(&new, path).map(|_| ())
    }

    pub fn junction(&mut self, path: &Path, target: &Path) -> Result<()> {
        let old = junction::target(path);
        if old.as_deref() == Some(target) {
            return Ok(());
        }
        if old.is_none() && exists(path) {
            return Err(Error::failed(
                format!("{} is a file or folder that VlyGet didn't make.", path.display()),
                "Move it away and try again.",
            ));
        }
        let undo = Undo::Junction { path: path.into(), target: old };
        self.step(undo, || format!("point {} to {}", path.display(), target.display()), || junction::set(path, target))
    }

    pub fn value(&mut self, key: &str, name: &str, value: Option<&Value>) -> Result<()> {
        let what = || format!("change {name} in the registry");
        let old = registry::read(key, name).doing(what)?;
        if old.as_ref() == value {
            return Ok(());
        }
        let undo = Undo::Value { key: key.into(), name: name.into(), value: old };
        self.step(undo, what, || match value {
            Some(value) => registry::write(key, name, value),
            None => registry::delete_value(key, name),
        })
    }

    /// Sets values in a key and leaves others alone, or removes the whole key.
    pub fn key(&mut self, key: &str, values: Option<&[(&str, Value)]>) -> Result<()> {
        let what = || format!("change {key} in the registry");
        let old = registry::values(key).doing(what)?;
        if old.is_none() && values.is_none() {
            return Ok(());
        }
        self.step(Undo::Key { key: key.into(), values: old }, what, || match values {
            Some(values) => values.iter().try_for_each(|(name, value)| registry::write(key, name, value)),
            None => registry::delete_key(key),
        })
    }

    /// Completes the change. After this, nothing is undone any more.
    pub fn commit(&mut self, record: &mut Record) -> Result<()> {
        if !self.observer.carry_on() {
            return Err(crate::package::cancelled());
        }
        self.crash_for_a_test();
        record.change = self.journal.change.clone();
        record.write(self.places)?;
        self.is_done = true;
        self.crash_for_a_test();
        clean_up(self.places);
        Ok(())
    }

    /// Undoes everything, and says so in the error if that isn't possible.
    pub fn fail(self, error: Error) -> Error {
        match undo(self.places) {
            Ok(()) => error,
            Err(problem) => Error {
                next: "Close the app if it's running and try again. VlyGet then finishes undoing it first.".into(),
                ..error.with_changed(format!("It was only partly undone: {problem}."))
            },
        }
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.is_done && self.places.journal().exists() {
            let _ = undo(self.places);
        } else if !self.is_done {
            clean_up(self.places); // only what was being prepared
        }
    }
}

/// Whether a VlyGet was stopped in the middle of a change.
pub fn is_interrupted(places: &Places) -> bool {
    places.journal().exists()
}

/// Finishes or undoes what an interrupted VlyGet left. The caller has the lock.
pub fn recover(places: &Places, observer: &mut dyn Observer) -> Result<()> {
    if is_interrupted(places) {
        undo(places).map_err(|problem| {
            let what = format!("VlyGet was interrupted earlier, and that can't be undone yet: {problem}.");
            Error::failed(what, "Close the app if it's running and try again.")
        })?;
        observer.warn("VlyGet was interrupted during an earlier change. That has been put right.");
    }
    clean_up(places);
    Ok(())
}

fn undo(places: &Places) -> std::result::Result<(), String> {
    let path = places.journal();
    let json = match std::fs::read(&path) {
        Ok(json) => json,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            clean_up(places);
            return Ok(());
        }
        // The work folder may have the only copy of something, so it has to stay.
        Err(error) => return Err(format!("{} can't be read: {error}", path.display())),
    };
    let journal: Journal =
        serde_json::from_slice(&json).map_err(|error| format!("{} is damaged: {error}", path.display()))?;
    // Without knowing this, undoing could be as wrong as not undoing.
    let record = Record::read(places).map_err(|error| error.what.trim_end_matches('.').to_string())?;
    let is_complete = record.change == journal.change;
    if !is_complete {
        // Everything is tried, so that as much as possible works again.
        let problems: Vec<String> =
            journal.undo.iter().rev().filter_map(|undo| undo.run().err()).map(|error| error.to_string()).collect();
        if let Some(problem) = problems.into_iter().next() {
            return Err(problem.trim_end_matches('.').to_string());
        }
    }
    clean_up(places);
    Ok(())
}

/// Removes the journal and everything that was only needed for a change. What's still in use stays until next time.
fn clean_up(places: &Places) {
    if std::fs::remove_file(places.journal()).is_err() && places.journal().exists() {
        return; // it still needs what's in the work folder
    }
    for entry in std::fs::read_dir(places.work()).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(entry.path());
    }
    let _ = std::fs::remove_dir(places.work());
}
