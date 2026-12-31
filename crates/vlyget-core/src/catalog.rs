//! The apps that were approved, by name. docs/format.md describes the file.

use crate::error::{Error, Kind, Result};
use crate::github::{Release, Repo};
use crate::names::{check_id, check_text};
use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const SCHEMA: u32 = 1;
pub const LARGEST: u64 = 4 << 20;

/// Fields that this version doesn't know are ignored, unlike in packages. Otherwise adding one would cut
/// off every older VlyGet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub schema: u32,
    pub apps: Vec<Listed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Its releases have the packages.
    pub repo: Repo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// Why nobody should have this app at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// Versions that nobody should install, each with the reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blocked_versions: BTreeMap<Version, String>,
}

impl Catalog {
    /// Reads it and checks everything in it.
    pub fn read(json: &[u8]) -> Result<Self> {
        Self::parse(json).map_err(|problem| {
            Error::new(
                Kind::Damaged,
                format!("The catalog can't be used: {problem}."),
                "VlyGet keeps using the last good catalog, if there is one. Try again later.",
            )
        })
    }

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
        let (mut ids, mut repos) = (HashSet::new(), HashSet::new());
        for app in &catalog.apps {
            app.check().map_err(|problem| format!("{:?}: {problem}", app.id))?;
            if !ids.insert(&app.id) || !repos.insert(app.repo.to_string().to_lowercase()) {
                return Err(format!("{:?} or its repository is in it twice", app.id));
            }
        }
        Ok(catalog)
    }

    /// The entry with this name.
    pub fn app(&self, id: &str) -> Option<&Listed> {
        self.apps.iter().find(|app| app.id == id)
    }

    /// The entry about an app. If it's known where that came from, only this decides, because
    /// anyone can give an app any ID.
    pub fn about(&self, id: &str, source: Option<&Repo>) -> Option<&Listed> {
        match source {
            Some(source) => self.apps.iter().find(|app| app.repo == *source),
            None => self.app(id),
        }
    }

    /// Apps that have every word somewhere. Those with it in their name come first.
    pub fn search(&self, text: &str) -> Vec<&Listed> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let is_match = |app: &&Listed| {
            let all = [&app.id, &app.name, &app.description].into_iter().chain(&app.keywords);
            let all = all.map(|text| text.to_lowercase()).collect::<Vec<_>>().join("\n");
            app.blocked.is_none() && words.iter().all(|word| all.contains(word))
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

impl Listed {
    fn check(&self) -> std::result::Result<(), String> {
        check_id(&self.id)?;
        check_text("name", &self.name, 64)?;
        check_text("description", &self.description, 300)?;
        self.keywords.iter().try_for_each(|keyword| check_text("keyword", keyword, 40))?;
        self.blocked.iter().chain(self.blocked_versions.values()).try_for_each(|why| check_text("reason", why, 200))
    }

    /// Why this version can't be installed.
    pub fn blocks(&self, version: Version) -> Option<&String> {
        self.blocked.as_ref().or(self.blocked_versions.get(&version))
    }
}

/// The newest release that isn't blocked.
pub fn newest_good<'a>(listed: Option<&Listed>, releases: &'a [Release]) -> Option<&'a Release> {
    releases.iter().find(|release| listed.is_none_or(|app| app.blocks(release.version).is_none()))
}

/// What's known about one version of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advice {
    /// With the reason.
    Unchecked(String),
    NotListed,
    /// Nothing newer that's good.
    Newest,
    Newer(Version),
    Blocked {
        reason: String,
        instead: Option<Version>,
        /// Not only this version.
        is_whole_app: bool,
    },
}

impl Advice {
    pub fn about(listed: Option<&Listed>, releases: &[Release], version: Version) -> Self {
        let newest = newest_good(listed, releases).map(|release| release.version);
        if let Some((app, reason)) = listed.and_then(|app| Some((app, app.blocks(version)?))) {
            let reason = reason.trim_end_matches('.').into();
            return Advice::Blocked { reason, instead: newest, is_whole_app: app.blocked.is_some() };
        }
        match newest {
            Some(newest) if newest > version => Advice::Newer(newest),
            Some(_) => Advice::Newest,
            None if listed.is_none() => Advice::NotListed,
            None => Advice::Unchecked("VlyGet hasn't looked for its releases yet".into()),
        }
    }

    /// A blocked version isn't installed, and there's no way past that.
    pub fn check(&self, name: &str, version: Version) -> Result<()> {
        let Advice::Blocked { reason, instead, is_whole_app } = self else { return Ok(()) };
        if *is_whole_app {
            return Err(Error::new(
                Kind::Blocked,
                format!("{name} is blocked: {reason}."),
                "VlyGet doesn't install it.",
            ));
        }
        let next = match instead {
            Some(instead) => format!("The newest good version is {instead}. Install that one by its name."),
            None => "Look for another version later.".into(),
        };
        Err(Error::new(Kind::Blocked, format!("{name} {version} is blocked: {reason}."), next))
    }

    pub fn is_blocked(&self) -> bool {
        matches!(self, Advice::Blocked { .. })
    }
}
