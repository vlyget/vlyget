//! The catalog: a draft that `add` and `withdraw` change, and the signed one that people get.
//!
//! In its folder there's `draft.json`, `catalog.vlycat`, and the icons of the apps for the website.

use crate::key::Key;
use serde::{Deserialize, Serialize};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use vlyget_core::catalog::{Catalog, Listed, Release, SCHEMA};
use vlyget_core::envelope::{LARGEST_CATALOG, seal};
use vlyget_core::record::write_file;
use vlyget_core::time::{DAY, Day, Time};
use vlyget_core::trust::{Purpose, Trust};
use vlyget_core::windows::http;
use vlyget_core::{Error, Kind, Package, Result, Version, places};

/// Good versions of each app that stay in the catalog. Withdrawn ones always stay, so that everyone hears of it.
const MOST_VERSIONS: usize = 10;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    apps: Vec<Listed>,
}

fn draft_path(folder: &Path) -> PathBuf {
    folder.join("draft.json")
}
pub fn signed_path(folder: &Path) -> PathBuf {
    folder.join("catalog.vlycat")
}
pub fn icon_path(folder: &Path, id: &str) -> PathBuf {
    folder.join("icons").join(format!("{id}.png"))
}

fn read_draft(folder: &Path) -> Result<Draft> {
    let path = draft_path(folder);
    match std::fs::read(&path) {
        Ok(json) => serde_json::from_slice(&json).map_err(|error| {
            Error::failed(format!("{} is damaged: {error}", path.display()), "Correct it, or get it back from Git.")
        }),
        // Starting again from nothing would drop every app at the next signing.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && signed_path(folder).exists() => {
            Ok(Draft { apps: read_signed(folder)?.apps })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Draft::default()),
        Err(error) => Err(Error::failed(format!("Could not read {}: {error}", path.display()), "Try again.")),
    }
}

fn write_draft(folder: &Path, draft: &Draft) -> Result<()> {
    let bad = |problem: String| Error::new(Kind::Usage, format!("The catalog wouldn't be right: {problem}."), "");
    as_catalog(draft, 1, 1).check().map_err(bad)?;
    let json = serde_json::to_string_pretty(draft).expect("it's only text and numbers") + "\n";
    save(&draft_path(folder), json.as_bytes())
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    write_file(path, bytes).map_err(|error| Error::failed(format!("Could not write {}: {error}", path.display()), ""))
}

fn as_catalog(draft: &Draft, serial: u64, days: u32) -> Catalog {
    let created = Time::now();
    let expires = Time(created.0 + i64::from(days) * DAY);
    Catalog { schema: SCHEMA, serial, created, expires, apps: draft.apps.clone() }
}

/// The last one that was signed. It's checked like VlyGet does.
pub fn read_signed(folder: &Path) -> Result<Catalog> {
    let path = signed_path(folder);
    let bytes = std::fs::read(&path).map_err(|error| {
        let what = format!("Could not read {}: {error}", path.display());
        Error::new(Kind::NotFound, what, "Sign one first, with: vlyget-publish sign-catalog")
    })?;
    Catalog::open(&bytes, &Trust::built_in())
        .map_err(|error| Error { next: "Get the last published one back, for example from Git.".into(), ..error })
}

/// From its public address, so that it's sure that others can get it, and that it's this file.
pub fn add(folder: &Path, url: &str, keywords: Option<&str>, released: Day) -> Result<()> {
    let mut draft = read_draft(folder)?;
    println!("Downloading {url}");
    let temporary = std::env::temp_dir().join(format!("vlyget-publish-{}.vly", vlyget_core::transaction::new_name()));
    let result = (|| {
        let mut file = std::fs::File::create_new(&temporary)
            .map_err(|error| Error::failed(format!("Could not create a temporary file: {error}"), ""))?;
        http::get(url, vlyget_core::header::LARGEST_TOTAL, &mut file, &mut |_| true)?;
        drop(file);
        let package = Package::open(&temporary, &Trust::built_in())?;
        package.check()?;
        add_package(folder, &mut draft, &package, url, keywords, released)
    })();
    let _ = std::fs::remove_file(temporary);
    result?;
    write_draft(folder, &draft)?;
    println!("It's in {}. When you're done: vlyget-publish sign-catalog", draft_path(folder).display());
    Ok(())
}

fn add_package(
    folder: &Path,
    draft: &mut Draft,
    package: &Package,
    url: &str,
    keywords: Option<&str>,
    released: Day,
) -> Result<()> {
    let header = &package.header;
    let (name, version) = (&header.name, header.version);
    let sha256 = package.sha256()?;
    let release = Release { version, url: url.into(), size: package.size, sha256, released, withdrawn: None };
    let index = draft.apps.iter().position(|app| app.id == header.id).unwrap_or_else(|| {
        draft.apps.push(Listed {
            id: header.id.clone(),
            name: String::new(),
            description: String::new(),
            homepage: String::new(),
            license: String::new(),
            keywords: Vec::new(),
            changes: Vec::new(),
            accent: None,
            latest: None,
            versions: Vec::new(),
        });
        draft.apps.len() - 1
    });
    let app = &mut draft.apps[index];
    if let Some(there) = app.release(version) {
        let what = format!("{name} {version} is already in the catalog");
        return Err(if there.sha256 == release.sha256 {
            Error::new(Kind::Conflict, format!("{what}."), "")
        } else {
            let next = "A published version should never change. Make a new version instead.";
            Error::new(Kind::Conflict, format!("{what}, with other contents."), next)
        });
    }
    app.versions.push(release);
    app.versions.sort_by_key(|release| std::cmp::Reverse(release.version));
    let mut good = 0;
    app.versions.retain(|release| {
        good += usize::from(release.withdrawn.is_none());
        release.withdrawn.is_some() || good <= MOST_VERSIONS
    });
    app.latest = app.newest_good();
    // An older version that's added later doesn't change what people see.
    if app.latest == Some(version) || app.name.is_empty() {
        app.name = name.clone();
        app.description = header.description.clone();
        app.homepage = header.homepage.clone();
        app.license = header.license.clone();
        app.changes = header.changes.clone();
        app.accent = header.look.accent.clone();
        if let Some(icon) = &header.look.icon {
            save(&icon_path(folder, &header.id), &package.read_file(icon)?)?;
        }
    }
    if let Some(keywords) = keywords {
        app.keywords =
            keywords.split(',').map(|word| word.trim().to_string()).filter(|word| !word.is_empty()).collect();
    }
    draft.apps.sort_by(|a, b| a.id.cmp(&b.id));
    println!("Added {name} {version}, signed by {}", package.signed_by);
    Ok(())
}

pub fn withdraw(folder: &Path, id: &str, version: Version, reason: &str) -> Result<()> {
    let mut draft = read_draft(folder)?;
    let missing = |what: String| Error::new(Kind::NotFound, what, "Check the name and version in the draft.");
    let app = draft.apps.iter_mut().find(|app| app.id == id);
    let app = app.ok_or_else(|| missing(format!("The catalog has no app called {id:?}.")))?;
    let release = app.versions.iter_mut().find(|release| release.version == version);
    let release = release.ok_or_else(|| missing(format!("The catalog doesn't have {id} {version}.")))?;
    release.withdrawn = Some(reason.into());
    app.latest = app.newest_good();
    let (name, latest) = (app.name.clone(), app.latest);
    write_draft(folder, &draft)?;
    println!("{name} {version} is withdrawn in the draft: {reason}");
    match latest {
        Some(latest) => println!("People are now offered {latest}."),
        None => println!("There's no good version left, so nobody can install {name} now."),
    }
    println!("It only counts once it's signed and uploaded: vlyget-publish sign-catalog");
    Ok(())
}

pub fn sign(folder: &Path, key: &Path, days: u32, serial: Option<u64>) -> Result<()> {
    let usage = |what: &str, next: &str| Error::new(Kind::Usage, what, next);
    if !(1..=366).contains(&days) {
        return Err(usage("A catalog can be good for 1 to 366 days.", "Choose another number for --days."));
    }
    let old = if signed_path(folder).exists() { Some(read_signed(folder)?) } else { None };
    let serial = match (&old, serial) {
        (Some(old), None) => old.serial + 1,
        (Some(old), Some(serial)) if serial > old.serial => serial,
        (Some(old), Some(_)) => {
            let what = format!("The last catalog has number {}, and VlyGet refuses a lower one.", old.serial);
            return Err(usage(&what, "Leave out --serial."));
        }
        (None, Some(serial)) if serial > 0 => serial,
        (None, _) => {
            let what = format!("There's no last catalog at {}.", signed_path(folder).display());
            return Err(usage(
                &what,
                "If this is the first one ever, add --serial 1. If not, get the last one back first.",
            ));
        }
    };
    let catalog = as_catalog(&read_draft(folder)?, serial, days);
    catalog.check().map_err(|problem| usage(&format!("The draft can't be used: {problem}."), "Correct draft.json."))?;

    println!("Catalog number {serial}, good until {}. Changes since the last one:\n", catalog.expires.day());
    let changes = changes(old.as_ref().map_or(&[], |old| &old.apps), &catalog.apps);
    changes.iter().for_each(|line| println!("  {line}"));
    if changes.is_empty() {
        println!("  None. It's only good for longer.");
    }
    confirm()?;
    let key = Key::open(key, Purpose::Catalog)?;
    let json = serde_json::to_vec(&catalog).expect("it's only text and numbers");
    if json.len() > LARGEST_CATALOG {
        return Err(usage("The catalog would be too large.", "Remove old versions from draft.json."));
    }
    let bytes = seal(Purpose::Catalog, &key.public.public, &json, |bytes| key.sign(bytes));
    let trust = Trust::built_in();
    if !trust.keys().contains(&key.public) {
        return Err(Error::new(
            Kind::Untrusted,
            format!("VlyGet doesn't trust the key {}, so nobody could use this catalog.", key.public.id()),
            "Add the key to crates/vlyget-core/trusted-keys.txt and build this program again.",
        ));
    }
    Catalog::open(&bytes, &trust)?;
    let path = signed_path(folder);
    save(&path, &bytes)?;
    println!("\nSigned {}", path.display());
    println!("\nTo publish it, upload it so that it's at\n  {}", places::CATALOG_URL);
    println!("Then make the website again: vlyget-publish site --out FOLDER");
    Ok(())
}

/// Everything that's different, for someone who has to agree with it.
fn changes(old: &[Listed], new: &[Listed]) -> Vec<String> {
    let mut lines = Vec::new();
    let find = |apps: &[Listed], id: &str| apps.iter().find(|app| app.id == id).cloned();
    for app in old.iter().filter(|app| find(new, &app.id).is_none()) {
        lines.push(format!("- {} is REMOVED", app.id));
    }
    for app in new {
        let id = &app.id;
        let was = find(old, id);
        if was.is_none() {
            lines.push(format!("+ {id}: a new app, {:?}", app.name));
        }
        let versions = |app: Option<&Listed>| app.map_or(Vec::new(), |app| app.versions.clone());
        let was_versions = versions(was.as_ref());
        for release in &app.versions {
            let version = release.version;
            let withdrawn =
                |reason: &Option<String>| reason.as_ref().map_or("good".into(), |why| format!("withdrawn: {why}"));
            match was_versions.iter().find(|old| old.version == version) {
                None => {
                    lines.push(format!("+ {id} {version}, {}", withdrawn(&release.withdrawn)));
                    lines.push(format!("    {}", release.url));
                    lines.push(format!("    {} bytes, SHA-256 {}", release.size, release.sha256));
                }
                Some(old) if old == release => {}
                Some(old) if (&old.sha256, old.size, &old.url) != (&release.sha256, release.size, &release.url) => {
                    lines.push(format!("! {id} {version} has ANOTHER FILE than before"));
                    lines.push(format!("    was {} {}", old.sha256, old.url));
                    lines.push(format!("    now {} {}", release.sha256, release.url));
                }
                Some(old) if old.withdrawn != release.withdrawn => {
                    lines.push(format!(
                        "! {id} {version} was {}, now {}",
                        withdrawn(&old.withdrawn),
                        withdrawn(&release.withdrawn)
                    ));
                }
                Some(old) => {
                    lines.push(format!("! {id} {version}: released {}, was {}", release.released, old.released))
                }
            }
        }
        for gone in was_versions.iter().filter(|old| app.release(old.version).is_none()) {
            lines.push(format!("- {id} {} is no longer listed", gone.version));
        }
        if let Some(was) = was {
            let latest = |app: &Listed| app.latest.map_or("none".into(), |latest| latest.to_string());
            for (what, was, now) in [
                ("newest version", latest(&was), latest(app)),
                ("name", was.name, app.name.clone()),
                ("description", was.description, app.description.clone()),
                ("homepage", was.homepage, app.homepage.clone()),
                ("license", was.license, app.license.clone()),
                ("keywords", was.keywords.join(", "), app.keywords.join(", ")),
                ("changes", was.changes.join("; "), app.changes.join("; ")),
                ("accent", was.accent.unwrap_or_default(), app.accent.clone().unwrap_or_default()),
            ] {
                if was != now {
                    lines.push(format!("! {id}: {what} was {was:?}, now {now:?}"));
                }
            }
        }
    }
    lines
}

fn confirm() -> Result<()> {
    let answer = if places::IS_FOR_TESTS
        && let Ok(answer) = std::env::var("VLYGET_TEST_ANSWER")
    {
        answer
    } else if std::io::stdin().is_terminal() {
        print!("\nSign this? Type yes: ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        let _ = std::io::stdin().read_line(&mut answer);
        answer
    } else {
        let what = "Signing needs you to agree, and there's no interactive terminal.";
        return Err(Error::new(Kind::NeedsAnswer, what, "Run it in a terminal yourself."));
    };
    if answer.trim().eq_ignore_ascii_case("yes") {
        Ok(())
    } else {
        Err(Error::new(Kind::Cancelled, "It isn't signed.", ""))
    }
}

pub fn verify(path: &Path) -> Result<()> {
    let bytes = std::fs::read(path)
        .map_err(|error| Error::new(Kind::NotFound, format!("Could not read {}: {error}", path.display()), ""))?;
    let catalog = Catalog::open(&bytes, &Trust::built_in())?;
    println!("{} is good. VlyGet would use it, if it had none with a higher number.", path.display());
    println!("  Number  {}", catalog.serial);
    println!("  Created {}", catalog.created);
    println!("  Expires {}{}", catalog.expires, if catalog.is_expired() { "  EXPIRED" } else { "" });
    for app in &catalog.apps {
        let latest = app.latest.map_or("no good version".into(), |latest| latest.to_string());
        println!("  {} {latest} ({} versions)", app.id, app.versions.len());
    }
    Ok(())
}
