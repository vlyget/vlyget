//! Where an app comes from: a GitHub repository, whose releases have its packages.

use crate::error::{Error, Kind, Result};
use crate::header::LARGEST_TOTAL;
use crate::time::{Day, Time};
use crate::version::Version;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// GitHub doesn't care about capitals in these, so neither does comparing two.
#[derive(Debug, Clone)]
pub struct Repo {
    pub owner: String,
    pub name: String,
}

impl PartialEq for Repo {
    fn eq(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }
}
impl Eq for Repo {}

impl fmt::Display for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://github.com/{}/{}", self.owner, self.name)
    }
}

/// Without the `https://`, if there's one.
fn on_github(text: &str) -> Option<&str> {
    let text = text.strip_prefix("https://").or(text.strip_prefix("http://")).unwrap_or(text);
    let text = text.strip_prefix("www.").unwrap_or(text);
    let host = text.get(..11).filter(|host| host.eq_ignore_ascii_case("github.com/"))?;
    Some(&text[host.len()..])
}

/// Whether someone who typed this meant an address, also if it can't be used.
pub fn is_address(text: &str) -> bool {
    text.contains("://") || on_github(text).is_some()
}

impl FromStr for Repo {
    type Err = String;

    /// The address as it's in a browser, also of the page with all releases.
    fn from_str(text: &str) -> std::result::Result<Self, String> {
        let problem =
            || format!("{text:?} isn't the address of a repository on GitHub, such as https://github.com/owner/name");
        let path = on_github(text).ok_or_else(problem)?;
        let path = path.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
        let path = path.strip_suffix("/releases/latest").or(path.strip_suffix("/releases")).unwrap_or(path);
        let (owner, name) = path.split_once('/').ok_or_else(problem)?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let is_owner = (1..=39).contains(&owner.len()) && owner.chars().all(is_plain);
        let is_name = (1..=100).contains(&name.len())
            && name.chars().all(|c| is_plain(c) || c == '.' || c == '_')
            && !name.chars().all(|c| c == '.');
        if is_owner && is_name { Ok(Self { owner: owner.into(), name: name.into() }) } else { Err(problem()) }
    }
}

impl Serialize for Repo {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Repo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

/// A release that has a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: Version,
    /// Of the `.vly`.
    pub url: String,
    pub size: u64,
    /// As GitHub worked it out when the file was uploaded. Old files don't have one.
    pub sha256: Option<String>,
    pub released: Day,
}

/// What GitHub says about a repository's releases, as a list of those that VlyGet can use. The newest first.
///
/// Drafts and pre-releases don't count, and neither does one whose tag isn't a version, or that doesn't have
/// exactly one `.vly`.
pub fn read_releases(json: &[u8]) -> Result<Vec<Release>> {
    #[derive(Deserialize)]
    struct Item {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
        published_at: Option<String>,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        size: u64,
        digest: Option<String>,
    }
    let items: Vec<Item> = serde_json::from_slice(json).map_err(|error| {
        Error::new(Kind::Network, format!("GitHub's answer can't be used: {error}."), "Try again later.")
    })?;
    let release = |item: Item| {
        if item.draft || item.prerelease {
            return None;
        }
        let version = item.tag_name.strip_prefix('v').unwrap_or(&item.tag_name).parse().ok()?;
        let mut packages = item.assets.into_iter().filter(|asset| asset.name.to_lowercase().ends_with(".vly"));
        let (package, None) = (packages.next()?, packages.next()) else { return None };
        crate::names::check_url("address", &package.browser_download_url).ok()?;
        let is_possible = package.size > 0 && package.size <= LARGEST_TOTAL;
        let sha256 = package.digest.and_then(|digest| Some(digest.strip_prefix("sha256:")?.to_lowercase()));
        is_possible.then_some(Release {
            version,
            url: package.browser_download_url,
            size: package.size,
            sha256,
            released: item.published_at?.parse::<Time>().ok()?.day(),
        })
    };
    let mut releases: Vec<Release> = items.into_iter().filter_map(release).collect();
    releases.sort_by_key(|release| std::cmp::Reverse(release.version));
    releases.dedup_by_key(|release| release.version);
    Ok(releases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let expected: Repo = "https://github.com/some-one/an.app_1".parse().unwrap();
        for same in [
            "https://github.com/Some-One/An.App_1",
            "https://github.com/some-one/an.app_1/",
            "https://github.com/some-one/an.app_1.git",
            "https://github.com/some-one/an.app_1/releases",
            "https://github.com/some-one/an.app_1/releases/latest",
            "https://github.com/some-one/an.app_1?tab=readme#top",
            "https://www.github.com/some-one/an.app_1",
            "github.com/some-one/an.app_1",
        ] {
            assert!(is_address(same) && same.parse() == Ok(expected.clone()), "{same}");
        }
        for wrong in [
            "https://github.com/some-one",
            "https://github.com/",
            "https://github.com/a/..",
            "https://github.com/a/b/tree/main",
            "https://github.com/a b/c",
            "https://github.com/a/b%2F..",
            "https://github.com.example.com/a/b",
            "https://user@github.com/a/b",
            "https://example.com/a/b",
            "https://example.com/github.com/a/b",
        ] {
            assert!(is_address(wrong) && wrong.parse::<Repo>().is_err(), "{wrong}");
        }
        assert!(!is_address("driftglass") && !is_address("folder/a.vly") && !is_address("C:\\a.vly"));
    }

    #[test]
    fn which_releases_count() {
        let asset = |name: &str| serde_json::json!({ "name": name, "browser_download_url": format!("https://github.com/a/b/{name}"), "size": 5, "digest": "sha256:AB" });
        let release = |tag: &str, assets: &[&str]| {
            serde_json::json!({
                "tag_name": tag, "draft": false, "prerelease": false, "published_at": "2027-01-02T03:04:05Z",
                "assets": assets.iter().map(|name| asset(name)).collect::<Vec<_>>(),
            })
        };
        let mut early = release("v9.0.0", &["a.vly"]);
        early["prerelease"] = true.into();
        let mut draft = release("v8.0.0", &["a.vly"]);
        draft["draft"] = true.into();
        draft["published_at"] = serde_json::Value::Null;
        let list = serde_json::json!([
            release("v1.2.0", &["setup.exe", "a.vly"]),
            early,
            draft,
            release("v7.0.0", &["setup.exe"]),
            release("v6.0.0", &["a.vly", "b.vly"]),
            release("nightly", &["a.vly"]),
            release("1.10.0", &["A.VLY"]),
        ]);
        let found = read_releases(list.to_string().as_bytes()).unwrap();
        let versions: Vec<_> = found.iter().map(|release| release.version.to_string()).collect();
        assert_eq!(versions, ["1.10.0", "1.2.0"]);
        assert!(found[0].sha256.as_deref() == Some("ab") && found[0].released.to_string() == "2027-01-02");
        assert!(read_releases(b"{}").is_err() && read_releases(b"[]").unwrap().is_empty());
    }
}
