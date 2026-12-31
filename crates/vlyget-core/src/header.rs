//! The details of a package, as in `vlyget.json` and in the signed header.
//!
//! The two are the same, except that the header has the size and SHA-256 of each file.
//! docs/schema has both as a JSON Schema.

use crate::error::{Error, Kind, Result};
use crate::names::{self, OWN_FOLDER, check_different, check_id, check_part, check_path, check_text, check_url};
use crate::version::Version;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const SCHEMA: u32 = 1;
pub const MOST_FILES: usize = 4096;
/// Unpacked.
pub const LARGEST_FILE: u64 = 1 << 30;
pub const LARGEST_TOTAL: u64 = 2 << 30;
pub const LARGEST_PICTURE: u64 = 1 << 20;

/// What `vlyget.json` has. A file is a path, or a folder if it ends in `/`.
pub type Manifest = Details<String>;
/// What a package has.
pub type Header = Details<FileEntry>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Details<F> {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub description: String,
    pub license: String,
    pub homepage: String,
    pub files: Vec<F>,
    /// The program that the shortcut starts.
    pub run: String,
    pub arch: Arch,
    /// `10`, `11`, or a full version such as `10.0.22631`.
    pub min_windows: String,
    #[serde(default)]
    pub shortcut: bool,
    #[serde(default)]
    pub updates: Updates,
    /// Arguments for `run`, before the app is removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_uninstall: Vec<String>,
    /// The first argument of processes that only help the app, such as a watchdog. If only those
    /// were running, the app isn't opened after an update.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_args: Vec<String>,
    /// Where it keeps settings, such as `%APPDATA%\Driftglass`. Only `--purge` deletes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_folders: Vec<String>,
    /// What the developer says it changes. VlyGet doesn't check it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub setup: Setup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    /// How many bytes it takes in the package.
    pub packed: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X64,
    Arm64,
}

/// Who updates it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Updates {
    #[default]
    Vlyget,
    /// The app can also replace its own files. See docs/self-updating-apps.md.
    #[serde(rename = "self")]
    Itself,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Look {
    /// A PNG.
    #[serde(default)]
    pub icon: Option<String>,
    /// As `#rrggbb`.
    #[serde(default)]
    pub accent: Option<String>,
    /// A PNG.
    #[serde(default)]
    pub banner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Setup {
    /// Terminal commands, each with the program that it runs.
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    #[serde(default, skip_serializing, deserialize_with = "is_there")]
    environment: bool,
    #[serde(default, skip_serializing, deserialize_with = "is_there")]
    file_types: bool,
    #[serde(default, skip_serializing, deserialize_with = "is_there")]
    links: bool,
    #[serde(default, skip_serializing, deserialize_with = "is_there")]
    start_at_login: bool,
}

/// True for anything, even null.
fn is_there<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer).map(|_| true)
}

type Check = std::result::Result<(), String>;

impl<F> Details<F> {
    fn check(&self) -> Check {
        let ensure = |is_fine: bool, problem: &str| if is_fine { Ok(()) } else { Err(problem.to_string()) };
        check_id(&self.id)?;
        check_text("name", &self.name, 64)?;
        check_part(&self.name).map_err(|_| format!("{:?} can't be the name of a shortcut", self.name))?;
        check_text("description", &self.description, 300)?;
        check_text("license", &self.license, 64)?;
        check_url("homepage", &self.homepage)?;
        ensure(is_program(&self.run), "\"run\" has to be an .exe")?;
        minimum_build(&self.min_windows)?;
        ensure(self.before_uninstall.len() <= 10 && self.helper_args.len() <= 10, "there are too many arguments")?;
        for argument in self.before_uninstall.iter().chain(&self.helper_args) {
            check_text("argument", argument, 200)?;
        }
        ensure(self.data_folders.len() <= 10, "there are too many data folders")?;
        self.data_folders.iter().try_for_each(|folder| DataFolder::read(folder).map(|_| ()))?;
        ensure(self.changes.len() <= 20, "there are more than 20 changes")?;
        self.changes.iter().try_for_each(|change| check_text("change", change, 200))?;
        if let Some(accent) = &self.look.accent {
            ensure(accent_color(accent).is_some(), "the accent has to be a colour such as #8450a0")?;
        }

        let setup = &self.setup;
        for (is_used, name) in [
            (setup.environment, "environment"),
            (setup.file_types, "fileTypes"),
            (setup.links, "links"),
            (setup.start_at_login, "startAtLogin"),
        ] {
            ensure(!is_used, &format!("\"setup.{name}\" is not supported yet"))?;
        }
        ensure(setup.commands.len() <= 20, "there are more than 20 commands")?;
        for (name, program) in &setup.commands {
            names::check_command(name)?;
            ensure(is_program(program), &format!("the command {name:?} has to run an .exe"))?;
            ensure(name != "vlyget" || self.id == "vlyget", "the command \"vlyget\" is VlyGet's own")?;
        }
        Ok(())
    }
}

fn is_program(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".exe")
}

/// Reads JSON and explains what's wrong with it.
fn parse<T: for<'de> Deserialize<'de>>(json: &[u8]) -> std::result::Result<T, String> {
    #[derive(Deserialize)]
    struct Only {
        schema: u32,
    }
    let only: Only = serde_json::from_slice(json).map_err(|error| error.to_string())?;
    if only.schema != SCHEMA {
        return Err(format!("it has schema {}, and this version only knows {SCHEMA}", only.schema));
    }
    serde_json::from_slice(json).map_err(|error| error.to_string())
}

impl Manifest {
    /// `version` takes the place of the one in the file.
    pub fn read(json: &[u8], version: Option<Version>) -> Result<Self> {
        let read = || {
            let mut value: serde_json::Value = serde_json::from_slice(json).map_err(|error| error.to_string())?;
            if let (Some(version), Some(object)) = (version, value.as_object_mut()) {
                object.insert("version".into(), version.to_string().into());
            }
            let manifest: Self = parse(value.to_string().as_bytes())?;
            manifest.check()?;
            Ok(manifest)
        };
        read().map_err(|problem: String| {
            Error::new(Kind::Usage, format!("vlyget.json can't be used: {problem}."), "Correct it and try again.")
        })
    }
}

impl Header {
    /// Only for bytes whose signature is right.
    pub fn read(json: &[u8]) -> Result<Self> {
        let read = || {
            let header: Self = parse(json)?;
            header.check()?;
            header.check_files()?;
            Ok(header)
        };
        read().map_err(|problem: String| Error {
            next: "It may need a newer VlyGet.".into(),
            ..Error::untrusted(format!("This package can't be used: {problem}."))
        })
    }

    fn check_files(&self) -> Check {
        let ensure = |is_fine: bool, problem: String| if is_fine { Ok(()) } else { Err(problem) };
        ensure((1..=MOST_FILES).contains(&self.files.len()), format!("it doesn't have 1 to {MOST_FILES} files"))?;
        let mut total = 0;
        for file in &self.files {
            check_path(&file.path)?;
            let is_hash =
                file.sha256.len() == 64 && file.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            ensure(is_hash, format!("{} has no SHA-256", file.path))?;
            ensure(file.size <= LARGEST_FILE && file.packed <= LARGEST_FILE, format!("{} is too large", file.path))?;
            total += file.size.max(file.packed);
        }
        ensure(total <= LARGEST_TOTAL, "its files are too large together".into())?;
        check_different(self.files.iter().map(|file| file.path.as_str()))?;

        let find = |path: &str| self.files.iter().find(|file| file.path == path);
        let programs = std::iter::once(&self.run).chain(self.setup.commands.values());
        for program in programs {
            ensure(find(program).is_some() && !is_own(program), format!("{program} isn't one of its files"))?;
        }
        for picture in [&self.look.icon, &self.look.banner].into_iter().flatten() {
            let is_fine = is_own(picture) && find(picture).is_some_and(|file| file.size <= LARGEST_PICTURE);
            ensure(is_fine, format!("the picture {picture} is missing or too large"))?;
        }
        let pictures = [&self.look.icon, &self.look.banner];
        let stray = self.files.iter().find(|file| is_own(&file.path) && !pictures.contains(&&Some(file.path.clone())));
        ensure(stray.is_none(), format!("the folder {OWN_FOLDER} is VlyGet's own"))
    }

    pub fn file(&self, path: &str) -> Option<&FileEntry> {
        self.files.iter().find(|file| file.path == path)
    }

    pub fn run_file(&self) -> &FileEntry {
        self.file(&self.run).expect("reading the header checked it")
    }

    /// Once unpacked.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    pub fn updates_itself(&self) -> bool {
        self.updates == Updates::Itself
    }

    pub fn folders(&self) -> Vec<DataFolder> {
        self.data_folders.iter().filter_map(|folder| DataFolder::read(folder).ok()).collect()
    }
}

/// Whether it's in the folder for what VlyGet shows.
pub fn is_own(path: &str) -> bool {
    names::fold(path.split('/').next().unwrap_or_default()) == names::fold(OWN_FOLDER)
}

/// Red, green and blue.
pub fn accent_color(text: &str) -> Option<[u8; 3]> {
    text.strip_prefix('#').and_then(crate::envelope::unhex)
}

/// The Windows build that a package needs at least.
pub fn minimum_build(version: &str) -> std::result::Result<u32, String> {
    match version {
        "10" => Ok(10240),
        "11" => Ok(22000),
        _ => version
            .strip_prefix("10.0.")
            .filter(|build| build.len() == 5 && build.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|build| build.parse().ok())
            .ok_or_else(|| format!("{version:?} isn't a Windows version. Use 10, 11 or for example 10.0.22631")),
    }
}

/// A folder with an app's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFolder {
    pub is_roaming: bool,
    /// Below that, with at least one part.
    pub path: PathBuf,
}

impl DataFolder {
    fn read(text: &str) -> std::result::Result<Self, String> {
        let problem = || format!("{text:?} can't be a data folder. Use for example %APPDATA%\\Driftglass");
        let path = text.replace('\\', "/");
        let (root, path) = path.split_once('/').ok_or_else(problem)?;
        let is_roaming = match root {
            "%APPDATA%" => true,
            "%LOCALAPPDATA%" => false,
            _ => return Err(problem()),
        };
        check_path(path).map_err(|_| problem())?;
        // Shared by many apps, so nothing directly in there is one app's own.
        let shared =
            ["Microsoft", "Packages", "Programs", "Temp", "VlyGet", "Google", "Comms", "ConnectedDevicesPlatform"];
        let first = path.split('/').next().unwrap_or_default();
        if shared.iter().any(|shared| names::fold(shared) == names::fold(first)) || first.contains('~') {
            return Err(problem());
        }
        Ok(Self { is_roaming, path: path.split('/').collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn driftglass() -> serde_json::Value {
        serde_json::json!({
            "schema": 1, "id": "driftglass", "name": "Driftglass", "version": "0.5.2",
            "description": "Docks, Start menu and quick settings for Windows 11", "license": "MIT",
            "homepage": "https://github.com/driftglass-tb/driftglass", "files": ["driftglass.exe"],
            "run": "driftglass.exe", "arch": "x64", "minWindows": "11", "shortcut": true, "updates": "self",
            "beforeUninstall": ["--restore"], "changes": ["Uses a global keyboard hook"],
            "look": { "icon": "assets/icon.png", "accent": "#8450a0", "banner": null }, "setup": { "commands": {} }
        })
    }

    #[test]
    fn reads_a_manifest() {
        let manifest = Manifest::read(driftglass().to_string().as_bytes(), None).unwrap();
        assert!(manifest.version == Version(0, 5, 2) && manifest.updates == Updates::Itself);
        let manifest = Manifest::read(driftglass().to_string().as_bytes(), Some(Version(1, 0, 0))).unwrap();
        assert_eq!(manifest.version, Version(1, 0, 0));
    }

    #[test]
    fn says_what_is_wrong() {
        let problem = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut json = driftglass();
            change(&mut json);
            Manifest::read(json.to_string().as_bytes(), None).unwrap_err().what
        };
        for name in ["environment", "fileTypes", "links", "startAtLogin"] {
            for value in [serde_json::json!({}), serde_json::Value::Null] {
                let what = problem(&|json| json["setup"][name] = value.clone());
                assert!(what.contains(name) && what.contains("not supported yet"), "{what}");
            }
        }
        assert!(problem(&|json| json["schema"] = 2.into()).contains("schema 2"));
        assert!(problem(&|json| json["install"] = "x.ps1".into()).contains("install"));
        assert!(problem(&|json| json["id"] = "Drift".into()).contains("ID"));
        assert!(problem(&|json| json["run"] = "run.cmd".into()).contains(".exe"));
        assert!(problem(&|json| json["setup"]["commands"]["vlyget"] = "driftglass.exe".into()).contains("own"));
        assert!(problem(&|json| json["minWindows"] = "XP".into()).contains("Windows"));
        assert!(problem(&|json| json["look"]["accent"] = "red".into()).contains("accent"));
        assert!(problem(&|json| json["version"] = "1.0".into()).contains("version"));
    }

    /// So that nobody forgets the schemas when something is added.
    #[test]
    fn the_schemas_have_the_same_fields() {
        let mut json = driftglass();
        json["helperArgs"] = serde_json::json!(["--timer"]);
        json["dataFolders"] = serde_json::json!(["%APPDATA%\\Driftglass"]);
        let ours = serde_json::to_value(Manifest::read(json.to_string().as_bytes(), None).unwrap()).unwrap();
        let entry = FileEntry { path: "a".into(), size: 1, packed: 1, sha256: String::new() };
        let same = |ours: &serde_json::Value, schema: &serde_json::Value| {
            let names = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
            assert_eq!(names(ours), names(&schema["properties"]));
        };
        for text in [
            include_str!("../../../docs/schema/header.schema.json"),
            include_str!("../../../docs/schema/vlyget.schema.json"),
        ] {
            let schema: serde_json::Value = serde_json::from_str(text).unwrap();
            same(&ours, &schema);
            same(&ours["look"], &schema["properties"]["look"]);
            same(&ours["setup"], &schema["properties"]["setup"]);
            if schema["properties"]["files"]["items"]["type"] == "object" {
                same(&serde_json::to_value(&entry).unwrap(), &schema["properties"]["files"]["items"]);
            }
        }
    }

    #[test]
    fn data_folders_are_one_apps_own() {
        assert_eq!(
            DataFolder::read("%APPDATA%\\Driftglass").unwrap(),
            DataFolder { is_roaming: true, path: "Driftglass".into() }
        );
        for bad in [
            "%APPDATA%",
            "%APPDATA%\\",
            "%APPDATA%\\..",
            "%APPDATA%\\Microsoft",
            "%LOCALAPPDATA%\\vlyget\\apps",
            "C:\\x",
            "%USERPROFILE%\\x",
            "%APPDATA%\\a\\..\\..",
            "%LOCALAPPDATA%\\Temp",
            "x",
            "%LOCALAPPDATA%\\MICROS~1",
        ] {
            assert!(DataFolder::read(bad).is_err(), "{bad}");
        }
    }
}
