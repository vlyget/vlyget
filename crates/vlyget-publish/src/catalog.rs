//! The catalog: a draft that `add` and `withdraw` change, and the signed one that people get.
//!
//! In its folder there's `draft.json`, `catalog.vlycat`, and the icons of the apps for the website.

use crate::key::Key;
use serde::{Deserialize, Serialize};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use vlyget_core::catalog::{Catalog, Listed, Program, Release, SCHEMA};
use vlyget_core::envelope::{LARGEST_CATALOG, seal};
use vlyget_core::record::write_file;
use vlyget_core::time::{DAY, Day, Time};
use vlyget_core::trust::{Purpose, Trust};
use vlyget_core::windows::http;
use vlyget_core::{Error, Kind, Package, Result, Version, places};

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
pub fn add(folder: &Path, url: &str, exe: Option<&str>, keywords: Option<&str>, released: Day) -> Result<()> {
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
        let exe = exe.map(|url| find_program(url, &package)).transpose()?;
        add_package(folder, &mut draft, &package, url, exe, keywords, released)
    })();
    let _ = std::fs::remove_file(temporary);
    result?;
    write_draft(folder, &draft)?;
    println!("It's in {}. When you're done: vlyget-publish sign-catalog", draft_path(folder).display());
    Ok(())
}

/// The app's program on its own. It has to be exactly the one that's in the package.
fn find_program(url: &str, package: &Package) -> Result<Program> {
    println!("Downloading {url}");
    let file = package.header.run_file();
    let mut bytes = Vec::new();
    http::get(url, file.size, &mut bytes, &mut |_| true)?;
    if vlyget_core::package::hash(&bytes[..]).ok().as_ref() != Some(&file.sha256) {
        let what = format!("{url} isn't the same program as {} in the package.", file.path);
        return Err(Error::new(Kind::Conflict, what, "Publish the file that you packed."));
    }
    Ok(Program { url: url.into(), size: file.size, sha256: file.sha256.clone() })
}

fn add_package(
    folder: &Path,
    draft: &mut Draft,
    package: &Package,
    url: &str,
    exe: Option<Program>,
    keywords: Option<&str>,
    released: Day,
) -> Result<()> {
    let header = &package.header;
    let (name, version) = (&header.name, header.version);
    let sha256 = package.sha256()?;
    let release = Release { version, url: url.into(), size: package.size, sha256, released, exe, withdrawn: None };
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
    if !trust.has(&key.public) {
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

/// Everything that's different, for someone who has to agree with it. Each field on its own, so that one
/// difference can't hide another.
fn changes(old: &[Listed], new: &[Listed]) -> Vec<String> {
    let mut lines = Vec::new();
    for was in old.iter().filter(|was| !new.iter().any(|app| app.id == was.id)) {
        lines.push(format!("- {} is REMOVED, with {} versions", was.id, was.versions.len()));
    }
    for app in new {
        let id = &app.id;
        let was = old.iter().find(|was| was.id == *id);
        if was.is_none() {
            lines.push(format!("+ {id} is a new app"));
        }
        compare(&mut lines, id, was.map(app_fields), app_fields(app));
        for release in &app.versions {
            let was = was.and_then(|was| was.release(release.version));
            let name = format!("{id} {}", release.version);
            if was.is_none() {
                lines.push(format!("+ {name} is a new version"));
            }
            compare(&mut lines, &name, was.map(release_fields), release_fields(release));
        }
        for gone in was.iter().flat_map(|was| &was.versions).filter(|old| app.release(old.version).is_none()) {
            lines.push(format!("- {id} {} is no longer listed", gone.version));
        }
    }
    lines
}

fn compare<const N: usize>(
    lines: &mut Vec<String>,
    name: &str,
    was: Option<[(&str, String); N]>,
    now: [(&str, String); N],
) {
    for (index, (field, now)) in now.into_iter().enumerate() {
        match was.as_ref().map(|was| &was[index].1) {
            None if now.is_empty() => {}
            None => lines.push(format!("    {field}: {now}")),
            Some(was) if *was == now => {}
            Some(was) => lines.push(format!("! {name}: {field} was {was:?}, now {now:?}")),
        }
    }
}

/// With quotes, so that one item with a comma doesn't look like two.
fn list(items: &[String]) -> String {
    if items.is_empty() { String::new() } else { format!("{items:?}") }
}

fn app_fields(app: &Listed) -> [(&'static str, String); 8] {
    [
        ("name", app.name.clone()),
        ("description", app.description.clone()),
        ("homepage", app.homepage.clone()),
        ("license", app.license.clone()),
        ("keywords", list(&app.keywords)),
        ("changes", list(&app.changes)),
        ("accent", app.accent.clone().unwrap_or_default()),
        ("newest version", app.latest.map_or("none".into(), |latest| latest.to_string())),
    ]
}

fn release_fields(release: &Release) -> [(&'static str, String); 8] {
    let exe = |field: &dyn Fn(&Program) -> String| release.exe.as_ref().map_or(String::new(), field);
    [
        ("address", release.url.clone()),
        ("size", release.size.to_string()),
        ("SHA-256", release.sha256.clone()),
        ("program's address", exe(&|exe| exe.url.clone())),
        ("program's size", exe(&|exe| exe.size.to_string())),
        ("program's SHA-256", exe(&|exe| exe.sha256.clone())),
        ("released", release.released.to_string()),
        ("withdrawn", release.withdrawn.clone().unwrap_or_default()),
    ]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_difference_is_shown() {
        let app: Listed = serde_json::from_value(serde_json::json!({
            "id": "app", "name": "App", "description": "It does things", "homepage": "https://example.com", "license": "MIT",
            "keywords": ["one"], "changes": ["two"], "accent": "#8450a0", "latest": "1.0.0", "versions": [{
                "version": "1.0.0", "url": "https://example.com/1.vly", "size": 1, "sha256": "ab", "released": "2027-01-01",
            }],
        }))
        .unwrap();
        let mut other = app.clone();
        other.name = "Other".into();
        other.changes.clear();
        let release = &mut other.versions[0];
        release.url += "x";
        release.size = 2;
        release.released = "2027-01-02".parse().unwrap();
        release.withdrawn = Some("why".into());
        let shown = changes(std::slice::from_ref(&app), &[other]);
        assert_eq!(shown.len(), 6, "{shown:#?}");
        let with = |keywords: &[&str], changes: &[&str]| {
            let texts = |list: &[&str]| list.iter().map(|text| text.to_string()).collect();
            Listed { keywords: texts(keywords), changes: texts(changes), ..app.clone() }
        };
        let (two, one) = (with(&["a", "b"], &["c", "d"]), with(&["a, b"], &["c; d"]));
        assert_eq!(changes(&[two], &[one]).len(), 2, "items that only look the same");
        let new = changes(&[], std::slice::from_ref(&app)).join("\n");
        for text in ["It does things", "MIT", "one", "two", "#8450a0", "1.vly", "ab", "2027-01-01"] {
            assert!(new.contains(text), "{text}: {new}");
        }
        assert!(changes(std::slice::from_ref(&app), std::slice::from_ref(&app)).is_empty());
        assert_eq!(changes(&[app], &[]).len(), 1);
    }
}
