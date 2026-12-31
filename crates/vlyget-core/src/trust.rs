//! The public keys that are built in. Nothing outside the program can add one.

use crate::envelope::{hex, unhex};
use sha2::{Digest, Sha256};

/// What a key can sign. Each only works for its own kind of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Package,
    Catalog,
}

impl Purpose {
    pub fn name(self) -> &'static str {
        match self {
            Purpose::Package => "package",
            Purpose::Catalog => "catalog",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        [Purpose::Package, Purpose::Catalog].into_iter().find(|purpose| purpose.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKey {
    pub purpose: Purpose,
    pub public: [u8; 32],
    /// Who signs with it, as in "Signed by vlyth".
    pub owner: String,
}

/// The first 8 bytes of the SHA-256 of a public key. It only says which key to try.
pub fn key_id(public: &[u8; 32]) -> [u8; 8] {
    Sha256::digest(public)[..8].try_into().expect("a hash is longer than that")
}

impl TrustedKey {
    pub fn id(&self) -> String {
        hex(&key_id(&self.public))
    }
}

#[derive(Debug, Clone)]
pub struct Trust(Vec<TrustedKey>);

impl Trust {
    pub fn built_in() -> Self {
        #[cfg(feature = "test-hooks")]
        let list = include_str!("../test-keys.txt");
        #[cfg(not(feature = "test-hooks"))]
        let list = include_str!("../trusted-keys.txt");
        Self::read(list).expect("a test reads the same list")
    }

    pub fn read(list: &str) -> Result<Self, String> {
        let lines = list.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
        let key = |line: &str| {
            let mut parts = line.splitn(3, ' ').map(str::trim);
            let purpose = parts.next().and_then(Purpose::from_name)?;
            let public = parts.next().and_then(unhex)?;
            let owner = parts.next().filter(|owner| !owner.is_empty())?.to_string();
            Some(TrustedKey { purpose, public, owner })
        };
        let keys: Result<Vec<_>, _> = lines.map(|line| key(line).ok_or(format!("{line:?} isn't a key"))).collect();
        let keys = keys?;
        for (index, key) in keys.iter().enumerate() {
            if keys[..index].iter().any(|other| other.public == key.public) {
                return Err(format!("the key {} is there twice. A key can only have one purpose", key.id()));
            }
        }
        Ok(Self(keys))
    }

    pub fn find(&self, purpose: Purpose, id: [u8; 8]) -> Option<&TrustedKey> {
        self.0.iter().find(|key| key.purpose == purpose && key_id(&key.public) == id)
    }

    /// The owner's name doesn't matter for this.
    pub fn has(&self, key: &TrustedKey) -> bool {
        self.0.iter().any(|other| other.purpose == key.purpose && other.public == key.public)
    }

    pub fn keys(&self) -> &[TrustedKey] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_lists_can_be_read() {
        Trust::read(include_str!("../trusted-keys.txt")).unwrap();
        assert_eq!(Trust::read(include_str!("../test-keys.txt")).unwrap().keys().len(), 3);
    }

    #[test]
    fn odd_lists() {
        let key = "ab".repeat(32);
        assert_eq!(Trust::read(&format!("# x\n\npackage {key} some one\n")).unwrap().keys()[0].owner, "some one");
        for list in [
            format!("other {key} a"),
            "package ab a".into(),
            format!("package {key}"),
            format!("package {key} a\ncatalog {key} a"),
        ] {
            assert!(Trust::read(&list).is_err(), "{list}");
        }
    }
}
