//! Versions are three numbers, such as 1.2.3. There are no beta channels.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u32, pub u32, pub u32);

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let part = |part: &str| -> Option<u32> {
            let is_plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            // One way to write each version, so that no two folders are the same one.
            (is_plain && (part == "0" || !part.starts_with('0'))).then(|| part.parse().ok())?
        };
        let parts: Option<Vec<u32>> = text.split('.').map(part).collect();
        match parts.as_deref() {
            Some(&[a, b, c]) => Ok(Self(a, b, c)),
            _ => Err(format!("{text:?} isn't a version such as 1.2.3")),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ordinary_versions() {
        let version = |text: &str| text.parse::<Version>();
        assert!(version("0.10.0") > version("0.9.9"));
        assert_eq!(version("1.2.3").unwrap().to_string(), "1.2.3");
        for odd in ["", "1", "1.2", "1.2.3.4", "1.2.03", "1.2.3-beta", "+1.2.3", "1. 2.3", "99999999999.0.0", "١.2.3"]
        {
            assert!(version(odd).is_err(), "{odd}");
        }
    }
}
