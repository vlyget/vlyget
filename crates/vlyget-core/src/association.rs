//! Opening `.vly` files with VlyGet, for the current user.
//!
//! If someone chose another program in Windows, that's stored somewhere else and comes first. VlyGet never
//! touches it.

use crate::error::{Doing, Result};
use crate::header::Header;
use crate::places::{OWN_ID, Places, WINDOW};
use crate::setup::State;
use crate::transaction::Transaction;
use crate::windows::registry::{self, Hive, Value};

const EXTENSION: &str = ".vly";
/// What Windows calls the type.
const TYPE: &str = "VlyGet.Package";
/// The number of the icon for packages in the program, negative as Windows wants it.
const ICON: i32 = -2;

/// Only VlyGet's own package has this.
pub fn belongs_to(header: &Header) -> bool {
    header.id == OWN_ID && header.file(WINDOW).is_some()
}

/// The type's keys, each with what's in it. A later one can be inside an earlier one.
fn type_keys(places: &Places) -> [(String, Vec<(&'static str, Value)>); 4] {
    let window = places.current(OWN_ID).join(WINDOW);
    let window = window.display();
    let key = |path: &str| places.classes_key(&format!("{TYPE}{path}"));
    [
        (key(""), vec![("", Value::text("VlyGet Package"))]),
        (key("\\DefaultIcon"), vec![("", Value::text(&format!("\"{window}\",{ICON}")))]),
        (key("\\shell\\open"), vec![("FriendlyAppName", Value::text("VlyGet"))]),
        (key("\\shell\\open\\command"), vec![("", Value::text(&format!("\"{window}\" \"%1\"")))]),
    ]
}

pub fn register(places: &Places, txn: &mut Transaction) -> Result<()> {
    for (key, values) in type_keys(places) {
        // What something else changed since stays like that.
        let is_missing = |(name, _): &(&str, Value)| !matches!(registry::read(&key, name), Ok(Some(_)));
        let missing: Vec<_> = values.into_iter().filter(is_missing).collect();
        if !missing.is_empty() {
            txn.key(&key, Some(&missing))?;
        }
    }
    let extension = places.classes_key(EXTENSION);
    if usual(places)?.is_none_or(|usual| usual == TYPE) {
        txn.key(&extension, Some(&[("", Value::text(TYPE))]))?;
    }
    // This puts VlyGet in "Open with" in any case.
    let others = format!("{extension}\\OpenWithProgids");
    if registry::read(&others, TYPE).ok().flatten().is_none() {
        txn.key(&others, Some(&[(TYPE, Value::text(""))]))?;
    }
    Ok(())
}

/// What opens these files now: for this user, or else for everyone. One for everyone would be hidden by ours, so
/// that counts too.
fn usual(places: &Places) -> Result<Option<String>> {
    let what = || "read the type of .vly files".into();
    if let Some(own) = registry::read(&places.classes_key(EXTENSION), "").doing(what)? {
        // Even one that's empty or isn't text was put there by someone.
        return Ok(Some(own.as_text().unwrap_or_default()));
    }
    if !places.is_real {
        return Ok(None);
    }
    let everyone = registry::read_from(Hive::Machine, &format!("Software\\Classes\\{EXTENSION}"), "").doing(what)?;
    Ok(everyone.and_then(|usual| usual.as_text()).filter(|usual| !usual.is_empty()))
}

/// For `doctor`.
pub fn examine(places: &Places) -> State {
    let others = places.classes_key(&format!("{EXTENSION}\\OpenWithProgids"));
    let mut is_complete = true;
    for (key, values) in type_keys(places).into_iter().chain([(others, vec![(TYPE, Value::text(""))])]) {
        for (name, value) in values {
            match registry::read(&key, name) {
                Ok(Some(found)) if found != value => return State::Theirs,
                Ok(Some(_)) => {}
                _ => is_complete = false,
            }
        }
    }
    match usual(places) {
        _ if !is_complete => State::Missing,
        Ok(Some(usual)) if usual == TYPE => State::Good,
        Ok(None) => State::Missing,
        _ => State::Theirs,
    }
}

/// Takes away what `register` made, and leaves everything else.
pub fn unregister(places: &Places, txn: &mut Transaction) -> Result<()> {
    let extension = places.classes_key(EXTENSION);
    let others = format!("{extension}\\OpenWithProgids");
    let mut is_changed = false;
    // From the inside out, so that each key is empty by the time it's looked at.
    for (key, values) in type_keys(places).into_iter().rev() {
        for (name, value) in values {
            let found = registry::read(&key, name).ok().flatten();
            is_changed |= found.as_ref().is_some_and(|found| *found != value);
            if found == Some(value) {
                txn.value(&key, name, None)?;
            }
        }
        remove_if_empty(txn, &key)?;
        if key.ends_with("\\open") {
            remove_if_empty(txn, key.trim_end_matches("\\open"))?;
        }
    }
    if is_changed {
        txn.observer.warn("How .vly files are opened was changed by something else, so that was left alone.");
    }
    if registry::read(&others, TYPE).ok().flatten() == Some(Value::text("")) {
        txn.value(&others, TYPE, None)?;
    }
    if registry::read(&extension, "").ok().flatten() == Some(Value::text(TYPE)) {
        txn.value(&extension, "", None)?;
    }
    remove_if_empty(txn, &others)?;
    remove_if_empty(txn, &extension)
}

fn remove_if_empty(txn: &mut Transaction, key: &str) -> Result<()> {
    let is_empty = registry::values(key).is_ok_and(|values| values.is_some_and(|values| values.is_empty()))
        && registry::subkeys(Hive::User, key).is_ok_and(|keys| keys.is_empty());
    if is_empty { txn.key(key, None) } else { Ok(()) }
}
