//! What an app gets outside its own folder: a shortcut, terminal commands and an entry in Windows'
//! list of installed apps. It's planned first, so that it can be shown, and then done.

use crate::association;
use crate::error::{Doing, Error, Kind, Result};
use crate::header::Header;
use crate::names::fold;
use crate::places::Places;
use crate::record::{Applied, Command, Kept, Record};
use crate::time::Time;
use crate::transaction::{Transaction, exists};
use crate::windows::registry::{self, Hive, Value};
use crate::windows::{process, shortcut};
use std::path::{Path, PathBuf};

const ENTRY_CHANGED: &str = "The entry in Windows' installed apps was changed by something else, so it was left alone.";

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub shortcut: Option<PathBuf>,
    /// Name and program.
    pub commands: Vec<(String, String)>,
    pub adds_to_path: bool,
    pub warnings: Vec<String>,
}

fn is_inside(path: &Path, folder: &Path) -> bool {
    fold(&path.to_string_lossy()).starts_with(&(fold(&folder.to_string_lossy()) + "\\"))
}

/// Whether a shortcut is there and leads to this app.
fn is_our_shortcut(places: &Places, id: &str, path: &Path) -> bool {
    shortcut::target(path).is_some_and(|target| is_inside(&target, &places.app(id)))
}

fn command_files(places: &Places, name: &str) -> [PathBuf; 2] {
    ["exe", "launch"].map(|extension| places.commands().join(format!("{name}.{extension}")))
}

/// Finds out what can be done, without changing anything.
pub fn plan(places: &Places, record: &Record, header: &Header) -> Result<Plan> {
    plan_except(places, record, header, &[])
}

/// Without these commands, because something else took their place.
pub fn plan_except(places: &Places, record: &Record, header: &Header, except: &[String]) -> Result<Plan> {
    let mut plan = Plan::default();
    if header.shortcut {
        let path = places.programs.join(format!("{}.lnk", header.name));
        if exists(&path) && !is_our_shortcut(places, &header.id, &path) {
            plan.warnings
                .push(format!("The Start menu already has another {}, so VlyGet won't add a shortcut.", header.name));
        } else {
            plan.shortcut = Some(path);
        }
    }
    for (name, program) in header.setup.commands.iter().filter(|(name, _)| !except.contains(name)) {
        let owner = record.apps.iter().find(|(_, app)| app.setup.commands.contains_key(name)).map(|(id, _)| id);
        let own = record.apps.get(&header.id).and_then(|app| app.setup.commands.get(name));
        if !own.is_some_and(|command| is_our_command(places, name, command)) {
            let taken = |by: String| {
                Error::new(
                    Kind::Conflict,
                    format!("The command \"{name}\" is already used by {by}."),
                    "Remove that first.",
                )
            };
            if let Some(owner) = owner.filter(|owner| **owner != header.id) {
                return Err(taken(owner.clone()));
            }
            if let Some(file) = command_files(places, name).iter().find(|file| exists(file)) {
                return Err(taken(format!("a file that VlyGet didn't make, {}", file.display())));
            }
        }
        if let Some(other) = process::on_path(name, &places.commands()).filter(|_| places.is_real) {
            plan.warnings.push(format!("Typing \"{name}\" will still run {}, which comes first.", other.display()));
        }
        plan.commands.push((name.clone(), program.clone()));
    }
    if registry::exists(&places.uninstall_key(&header.id)) && !is_our_entry(places, &header.id) {
        if !record.apps.contains_key(&header.id) {
            return Err(Error::new(
                Kind::Conflict,
                format!(
                    "Windows' installed apps already has an entry VlyGet.{} that isn't from this VlyGet.",
                    header.id
                ),
                "Remove that app in Windows' settings first.",
            ));
        }
        plan.warnings.push(ENTRY_CHANGED.into());
    }
    plan.adds_to_path = !plan.commands.is_empty() && !is_on_path(places)?;
    Ok(plan)
}

impl Plan {
    /// For the user, before it's done.
    pub fn describe(&self, places: &Places, header: &Header) -> Vec<String> {
        let mut lines = vec![format!("Install to {}", places.version(&header.id, header.version).display())];
        if self.shortcut.is_some() {
            lines.push(format!("Add {} to the Start menu", header.name));
        }
        for (name, _) in &self.commands {
            lines.push(format!("Add the terminal command \"{name}\""));
        }
        if self.adds_to_path {
            lines.push(format!("Add {} to your PATH", places.commands().display()));
        }
        if association::belongs_to(header) {
            lines.push("Open .vly files with VlyGet, unless you chose something else".into());
        }
        lines.push("List it in Windows' installed apps".into());
        lines
    }

    /// Does it, and takes away what an earlier version had and this one doesn't.
    pub fn apply(
        &self,
        places: &Places,
        txn: &mut Transaction,
        record: &mut Record,
        kept: &Kept,
        old: &Applied,
    ) -> Result<Applied> {
        let header = &kept.header;
        let current = places.current(&header.id);
        let mut applied = Applied::default();

        let shortcut = self.shortcut.as_ref().map(|path| path.to_string_lossy().into_owned());
        if let Some(old) = old.shortcut.as_ref().filter(|old| Some(*old) != shortcut.as_ref()) {
            remove_shortcut(places, txn, &header.id, Path::new(old))?;
        }
        if let Some(path) = &self.shortcut {
            let new = txn.work.join("shortcut.lnk");
            shortcut::write(&new, &current.join(windows_path(&header.run)), &header.description)
                .doing(|| "make the shortcut".into())?;
            txn.replace(&new, path)?;
            applied.shortcut = shortcut;
        }

        for (name, command) in
            old.commands.iter().filter(|(old, _)| !self.commands.iter().any(|(name, _)| name == *old))
        {
            remove_command(places, txn, name, command)?;
        }
        if !self.commands.is_empty() {
            let launcher = places.launcher();
            let launcher = std::fs::read(&launcher).map_err(|error| {
                Error::failed(format!("Could not read {}: {error}", launcher.display()), "Install VlyGet again.")
            })?;
            let hash = crate::package::hash(&launcher[..]).doing(|| "check the launcher".into())?;
            for (name, program) in &self.commands {
                let [exe, launch] = command_files(places, name);
                if std::fs::read(&exe).ok().as_ref() != Some(&launcher) {
                    txn.write_file(&exe, &launcher)?;
                }
                let target = current.join(windows_path(program)).to_string_lossy().into_owned();
                txn.write_file(&launch, target.as_bytes())?;
                applied.commands.insert(name.clone(), Command { launcher: hash.clone(), target });
            }
            if !is_on_path(places)? {
                add_to_path(places, txn)?;
                record.added_to_path = true;
            }
        }

        if !registry::exists(&places.uninstall_key(&header.id)) || is_our_entry(places, &header.id) {
            list_in_windows(places, txn, kept)?;
        }
        if association::belongs_to(header) {
            association::register(places, txn)?;
        }
        Ok(applied)
    }
}

/// Takes everything away again, if it's still as VlyGet made it.
pub fn remove(places: &Places, txn: &mut Transaction, record: &mut Record, id: &str, applied: &Applied) -> Result<()> {
    if let Some(path) = &applied.shortcut {
        remove_shortcut(places, txn, id, Path::new(path))?;
    }
    for (name, command) in &applied.commands {
        remove_command(places, txn, name, command)?;
    }
    if record.apps.get(id).is_some_and(|app| association::belongs_to(&app.active.header)) {
        association::unregister(places, txn)?;
    }
    let is_last = !record.apps.iter().any(|(other, app)| other != id && !app.setup.commands.is_empty());
    if is_last && record.added_to_path {
        remove_from_path(places, txn)?;
        record.added_to_path = false;
    }
    let key = places.uninstall_key(id);
    let has_more = registry::subkeys(Hive::User, &key).is_ok_and(|keys| !keys.is_empty());
    if is_our_entry(places, id) && !has_more {
        txn.key(&key, None)?;
    } else if registry::exists(&key) {
        txn.observer.warn(ENTRY_CHANGED);
    }
    Ok(())
}

fn remove_shortcut(places: &Places, txn: &mut Transaction, id: &str, path: &Path) -> Result<()> {
    if is_our_shortcut(places, id, path) {
        txn.move_aside(path)?;
    } else if exists(path) {
        txn.observer.warn(format!("{} was changed by something else, so it was left alone.", path.display()));
    }
    Ok(())
}

/// The app may have changed its own version in there, so only the folder decides whose it is.
fn is_our_entry(places: &Places, id: &str) -> bool {
    let location = registry::read(&places.uninstall_key(id), "InstallLocation").ok().flatten();
    let location = location.and_then(|value| value.as_text());
    location.is_some_and(|location| fold(&location) == fold(&places.current(id).to_string_lossy()))
}

/// Whether nothing else took the place of its files. Missing ones are fine.
pub fn is_our_command(places: &Places, name: &str, command: &Command) -> bool {
    let [exe, launch] = command_files(places, name);
    let is_exe = !exists(&exe) || crate::package::hash_file(&exe).is_ok_and(|found| found == command.launcher);
    is_exe && (!exists(&launch) || std::fs::read_to_string(&launch).is_ok_and(|found| found == command.target))
}

fn remove_command(places: &Places, txn: &mut Transaction, name: &str, command: &Command) -> Result<()> {
    if !is_our_command(places, name, command) {
        txn.observer.warn(format!("The command \"{name}\" was changed by something else, so it was left alone."));
        return Ok(());
    }
    for file in command_files(places, name) {
        txn.move_aside(&file)?;
    }
    Ok(())
}

pub fn windows_path(path: &str) -> String {
    path.replace('/', "\\")
}

/// The entry in Windows' list of installed apps.
fn entry(places: &Places, kept: &Kept) -> [(&'static str, Value); 12] {
    let header = &kept.header;
    let current = places.current(&header.id);
    let uninstall = format!("\"{}\" uninstall {}", places.vlyget().display(), header.id);
    let text = |text: &str| Value::text(text);
    [
        ("DisplayName", text(&header.name)),
        ("DisplayVersion", text(&kept.version.to_string())),
        ("DisplayIcon", text(&current.join(windows_path(&header.run)).to_string_lossy())),
        ("Publisher", text(kept.source.as_ref().map_or("", |repo| &repo.owner))),
        ("InstallLocation", text(&current.to_string_lossy())),
        ("InstallDate", text(&Time::now().day().to_string().replace('-', ""))),
        ("EstimatedSize", Value::number((header.size() / 1024).min(u32::MAX.into()) as u32)),
        ("URLInfoAbout", text(&header.homepage)),
        ("UninstallString", text(&uninstall)),
        ("QuietUninstallString", text(&format!("{uninstall} --yes --quiet"))),
        ("NoModify", Value::number(1)),
        ("NoRepair", Value::number(1)),
    ]
}

fn list_in_windows(places: &Places, txn: &mut Transaction, kept: &Kept) -> Result<()> {
    txn.key(&places.uninstall_key(&kept.header.id), Some(&entry(places, kept)))
}

/// How something outside of VlyGet's folder is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Good,
    /// Or an old one that's still ours.
    Missing,
    /// Something else is there.
    Theirs,
}

/// For `doctor`: each thing that was set up, and how it is now.
pub fn examine(places: &Places, kept: &Kept, applied: &Applied) -> Vec<(String, State)> {
    let id = &kept.header.id;
    let mut found = Vec::new();
    if let Some(path) = &applied.shortcut {
        let path = Path::new(path);
        let target = places.current(id).join(windows_path(&kept.header.run));
        let state = match shortcut::target(path) {
            Some(found) if fold(&found.to_string_lossy()) == fold(&target.to_string_lossy()) => State::Good,
            _ if !exists(path) || is_our_shortcut(places, id, path) => State::Missing,
            _ => State::Theirs,
        };
        found.push(("The shortcut".into(), state));
    }
    for (name, command) in &applied.commands {
        let state = if !is_our_command(places, name, command) {
            State::Theirs
        } else if command_files(places, name).iter().any(|file| !exists(file)) {
            State::Missing
        } else {
            State::Good
        };
        found.push((format!("The command \"{name}\""), state));
    }
    let key = places.uninstall_key(id);
    let is_same = |(name, value): &(&str, Value)| {
        // That's when it was installed, which isn't today.
        *name == "InstallDate" || registry::read(&key, name).ok().flatten().as_ref() == Some(value)
    };
    let state = match registry::exists(&key) {
        true if entry(places, kept).iter().all(is_same) => State::Good,
        true if !is_our_entry(places, id) => State::Theirs,
        _ => State::Missing,
    };
    found.push(("The entry in Windows' installed apps".into(), state));
    found
}

// The PATH of the user. Everything else in it stays exactly as it was.

fn read_path(places: &Places) -> Result<Option<(Value, String)>> {
    let value = registry::read(&places.environment_key(), "Path").doing(|| "read your PATH".into())?;
    let Some(value) = value else { return Ok(None) };
    let text = value.as_text().filter(|text| {
        // Anything after the terminator would be lost.
        let same = if value.is_expanding() { Value::expanding(text) } else { Value::text(text) };
        same.data == value.data || same.data[..same.data.len() - 2] == value.data
    });
    match text {
        Some(text) => Ok(Some((value, text))),
        None => Err(Error::failed(
            "Your PATH is stored in an unusual way, and VlyGet doesn't want to damage it.",
            "Check \"Path\" under your user variables in Windows' environment variables.",
        )),
    }
}

fn is_same_folder(entry: &str, folder: &Path) -> bool {
    let tidy = |text: &str| fold(text.trim().trim_matches('"').trim_end_matches(['\\', '/'])).replace('/', "\\");
    let mut entry = tidy(entry);
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        entry = entry.replace("%LOCALAPPDATA%", &fold(&local.to_string_lossy()));
    }
    entry == tidy(&folder.to_string_lossy())
}

pub fn is_on_path(places: &Places) -> Result<bool> {
    let folder = places.commands();
    Ok(read_path(places)?.is_some_and(|(_, path)| path.split(';').any(|entry| is_same_folder(entry, &folder))))
}

fn set_path(places: &Places, txn: &mut Transaction, old: Option<&Value>, path: &str) -> Result<()> {
    let is_expanding = old.is_none_or(Value::is_expanding);
    let value = if is_expanding { Value::expanding(path) } else { Value::text(path) };
    txn.value(&places.environment_key(), "Path", Some(&value))
}

/// For `doctor`, if only this is missing.
pub fn repair_path(places: &Places, txn: &mut Transaction, record: &mut Record) -> Result<()> {
    if !is_on_path(places)? {
        add_to_path(places, txn)?;
        record.added_to_path = true;
    }
    Ok(())
}

fn add_to_path(places: &Places, txn: &mut Transaction) -> Result<()> {
    let folder = places.commands();
    let folder = folder.to_string_lossy();
    if folder.contains(';') {
        return Err(Error::failed(format!("{folder} can't be on the PATH, because of the ; in it."), ""));
    }
    let (old, mut path) = read_path(places)?.map_or((None, String::new()), |(value, path)| (Some(value), path));
    if !path.is_empty() && !path.ends_with(';') {
        path.push(';');
    }
    path.push_str(&folder);
    set_path(places, txn, old.as_ref(), &path)
}

fn remove_from_path(places: &Places, txn: &mut Transaction) -> Result<()> {
    let folder = places.commands();
    let Some((old, path)) = read_path(places)? else { return Ok(()) };
    let left: Vec<&str> = path.split(';').filter(|entry| *entry != folder.to_string_lossy()).collect();
    set_path(places, txn, Some(&old), &left.join(";"))
}
