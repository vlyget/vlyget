//! The signed list of apps and their versions. docs/format.md describes the file.

use crate::envelope;
use crate::error::{Error, Kind, Result};
use crate::header::{LARGEST_TOTAL, accent_color};
use crate::names::{check_id, check_text, check_url};
use crate::time::{Day, Time};
use crate::trust::{Purpose, Trust};
use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const SCHEMA: u32 = 1;

/// Fields that this version doesn't know are ignored, unlike in packages. Otherwise adding one would cut
/// off every older VlyGet, which then couldn't even update itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub schema: u32,
    /// Goes up with every catalog.
    pub serial: u64,
    pub created: Time,
    pub expires: Time,
    pub apps: Vec<Listed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub description: String,
    pub homepage: String,
    pub license: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    /// What the developer says it changes, for the website.
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub accent: Option<String>,
    /// The newest one that wasn't withdrawn. None if all of them were.
    pub latest: Option<Version>,
    /// The newest first.
    pub versions: Vec<Release>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: Version,
    /// Of the `.vly`.
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub released: Day,
    /// The same program without a package, for people who don't want to install it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<Program>,
    /// Why nobody should install it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Catalog {
    /// Checks the signature first, and then everything in it.
    pub fn open(mut bytes: &[u8], trust: &Trust) -> Result<Self> {
        let opened = envelope::open(&mut bytes, Purpose::Catalog, trust).map_err(not_this_file)?;
        if !bytes.is_empty() {
            return Err(not_this_file(Error::untrusted("There's something after the end of the catalog.")));
        }
        Self::parse(&opened.json)
            .map_err(|problem| not_this_file(Error::untrusted(format!("The catalog can't be used: {problem}."))))
    }

    /// For bytes whose signature is right.
    fn parse(json: &[u8]) -> std::result::Result<Self, String> {
        #[derive(Deserialize)]
        struct Only {
            schema: u32,
        }
        let only: Only = serde_json::from_slice(json).map_err(|error| error.to_string())?;
        if only.schema != SCHEMA {
            return Err(format!("it has schema {}, which needs a newer VlyGet", only.schema));
        }
        let catalog: Self = serde_json::from_slice(json).map_err(|error| error.to_string())?;
        catalog.check()?;
        Ok(catalog)
    }

    pub fn check(&self) -> std::result::Result<(), String> {
        let ensure = |is_fine: bool, problem: &str| if is_fine { Ok(()) } else { Err(problem.to_string()) };
        ensure(self.serial > 0, "it has no serial number")?;
        ensure(self.expires > self.created, "it expires before it was made")?;
        let mut ids = HashSet::new();
        for app in &self.apps {
            ensure(ids.insert(&app.id), &format!("{:?} is in it twice", app.id))?;
            app.check().map_err(|problem| format!("{:?}: {problem}", app.id))?;
        }
        Ok(())
    }

    pub fn app(&self, id: &str) -> Option<&Listed> {
        self.apps.iter().find(|app| app.id == id)
    }

    pub fn is_expired(&self) -> bool {
        Time::now() >= self.expires
    }

    /// Apps that have every word somewhere. Those with it in their name come first.
    pub fn search(&self, text: &str) -> Vec<&Listed> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let is_match = |app: &&Listed| {
            let all = [&app.id, &app.name, &app.description].into_iter().chain(&app.keywords);
            let all = all.map(|text| text.to_lowercase()).collect::<Vec<_>>().join("\n");
            words.iter().all(|word| all.contains(word))
        };
        let mut found: Vec<&Listed> = self.apps.iter().filter(is_match).collect();
        let is_in_name = |app: &Listed| {
            let name = format!("{}\n{}", app.id, app.name.to_lowercase());
            words.iter().all(|word| name.contains(word))
        };
        found.sort_by_key(|app| (!is_in_name(app), app.name.to_lowercase()));
        found
    }
}

/// The usual advice is about packages.
fn not_this_file(error: Error) -> Error {
    Error { next: "VlyGet keeps using the last good catalog, if there is one. Try again later.".into(), ..error }
}

impl Listed {
    fn check(&self) -> std::result::Result<(), String> {
        let ensure = |is_fine: bool, problem: &str| if is_fine { Ok(()) } else { Err(problem.to_string()) };
        check_id(&self.id)?;
        check_text("name", &self.name, 64)?;
        check_text("description", &self.description, 300)?;
        check_text("license", &self.license, 64)?;
        check_url("homepage", &self.homepage)?;
        self.keywords.iter().try_for_each(|keyword| check_text("keyword", keyword, 40))?;
        self.changes.iter().try_for_each(|change| check_text("change", change, 200))?;
        let is_color = self.accent.as_ref().is_none_or(|accent| accent_color(accent).is_some());
        ensure(is_color, "the accent has to be a colour such as #8450a0")?;
        for release in &self.versions {
            check_url("address", &release.url)?;
            ensure(release.size > 0 && release.size <= LARGEST_TOTAL, "a version has an impossible size")?;
            let is_hash = |text: &str| text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            ensure(is_hash(&release.sha256), "a version has no SHA-256")?;
            if let Some(exe) = &release.exe {
                check_url("address of the program", &exe.url)?;
                ensure(is_hash(&exe.sha256) && exe.size > 0, "a program has no SHA-256 or size")?;
            }
            release.withdrawn.iter().try_for_each(|reason| check_text("reason", reason, 200))?;
        }
        let is_ordered = self.versions.is_sorted_by(|a, b| a.version > b.version);
        ensure(is_ordered && !self.versions.is_empty(), "its versions aren't in order, from new to old")?;
        ensure(self.latest == self.newest_good(), "\"latest\" isn't the newest version that's still good")
    }

    pub fn newest_good(&self) -> Option<Version> {
        self.versions.iter().find(|release| release.withdrawn.is_none()).map(|release| release.version)
    }

    pub fn release(&self, version: Version) -> Option<&Release> {
        self.versions.iter().find(|release| release.version == version)
    }
}

/// What the catalog says about one version of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advice {
    /// The catalog isn't there, can't be read or has expired. With the reason.
    Unchecked(String),
    NotListed,
    /// Nothing newer that's good.
    Newest,
    Newer(Version),
    Withdrawn {
        reason: String,
        instead: Option<Version>,
    },
}

impl Advice {
    pub fn about(catalog: &Catalog, id: &str, version: Version) -> Self {
        let Some(app) = catalog.app(id) else { return Advice::NotListed };
        if let Some(reason) = app.release(version).and_then(|release| release.withdrawn.clone()) {
            return Advice::Withdrawn { reason, instead: app.latest };
        }
        match app.latest {
            Some(latest) if latest > version => Advice::Newer(latest),
            // An old catalog can't say that there's nothing newer.
            _ if catalog.is_expired() => Advice::Unchecked(format!("the catalog expired on {}", catalog.expires.day())),
            _ => Advice::Newest,
        }
    }

    /// A withdrawn version isn't installed, and there's no way past that.
    pub fn check(&self, name: &str, version: Version) -> Result<()> {
        let Advice::Withdrawn { reason, instead } = self else { return Ok(()) };
        let next = match instead {
            Some(instead) => format!("The newest good version is {instead}. Install that one by its name."),
            None => "There's no good version at the moment.".into(),
        };
        Err(Error::new(
            Kind::Withdrawn,
            format!("{name} {version} was withdrawn: {}.", reason.trim_end_matches('.')),
            next,
        ))
    }

    pub fn is_withdrawn(&self) -> bool {
        matches!(self, Advice::Withdrawn { .. })
    }
}
