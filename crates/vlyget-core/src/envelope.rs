//! What a package and the catalog have in common: a signed piece of JSON.
//!
//! See docs/format.md. The signature is checked over the exact bytes before anything looks at the
//! JSON. What kind of file it is comes first and is signed too, so that one can't pass for the other.

use crate::error::{Error, Result};
use crate::trust::{Purpose, Trust, TrustedKey};
use ed25519_dalek::{Signature, VerifyingKey};
use std::io::{ErrorKind, Read};

pub const FORMAT: u16 = 1;
/// Magic, format version, key ID and length.
pub const START: usize = 6 + 2 + 8 + 4;
pub const SIGNATURE: usize = 64;
/// Of the JSON.
pub const LARGEST_PACKAGE_HEADER: usize = 1 << 20;
pub const LARGEST_CATALOG: usize = 4 << 20;

impl Purpose {
    pub fn magic(self) -> &'static [u8; 6] {
        match self {
            Purpose::Package => b"VLYPKG",
            Purpose::Catalog => b"VLYCAT",
        }
    }
    fn largest(self) -> usize {
        match self {
            Purpose::Package => LARGEST_PACKAGE_HEADER,
            Purpose::Catalog => LARGEST_CATALOG,
        }
    }
    fn a_name(self) -> &'static str {
        match self {
            Purpose::Package => "a VlyGet package",
            Purpose::Catalog => "a VlyGet catalog",
        }
    }
}

#[derive(Debug)]
pub struct Opened<'a> {
    pub json: Vec<u8>,
    pub key: &'a TrustedKey,
    /// How many bytes this took. What comes after isn't covered by the signature.
    pub length: u64,
}

/// Reads the signed part. It's an error unless the signature is right and from a key for this purpose.
pub fn open<'a>(from: &mut impl Read, purpose: Purpose, trust: &'a Trust) -> Result<Opened<'a>> {
    let mut signed = vec![0; START];
    fill(from, &mut signed, purpose)?;
    if signed[..6] != purpose.magic()[..] {
        return Err(Error::untrusted(format!("This isn't {}.", purpose.a_name())));
    }
    let format = u16::from_le_bytes([signed[6], signed[7]]);
    if format != FORMAT {
        return Err(Error {
            next: "It needs a newer VlyGet.".into(),
            ..Error::untrusted(format!("This file has format version {format}, which this VlyGet doesn't know."))
        });
    }
    let id: [u8; 8] = signed[8..16].try_into().expect("that's 8 bytes");
    let length = u32::from_le_bytes(signed[16..20].try_into().expect("that's 4 bytes")) as usize;
    if length == 0 || length > purpose.largest() {
        return Err(Error::untrusted("This file is damaged: its header has an impossible size."));
    }
    let Some(key) = trust.find(purpose, id) else {
        return Err(Error::untrusted(format!(
            "This file isn't signed with a key that VlyGet trusts for {}. It says its key is {}.",
            purpose.a_name(),
            hex(&id)
        )));
    };
    signed.resize(START + length, 0);
    fill(from, &mut signed[START..], purpose)?;
    let mut signature = [0; SIGNATURE];
    fill(from, &mut signature, purpose)?;

    // Strict, so that there's only one valid signature for each file and key.
    let is_signed = VerifyingKey::from_bytes(&key.public)
        .is_ok_and(|public| public.verify_strict(&signed, &Signature::from_bytes(&signature)).is_ok());
    if !is_signed {
        return Err(Error::untrusted(
            "The signature is wrong. This file is damaged or was changed after it was signed.",
        ));
    }
    let json = signed.split_off(START);
    Ok(Opened { json, key, length: (START + length + SIGNATURE) as u64 })
}

fn fill(from: &mut impl Read, into: &mut [u8], purpose: Purpose) -> Result<()> {
    from.read_exact(into).map_err(|error| match error.kind() {
        ErrorKind::UnexpectedEof => {
            Error::untrusted(format!("This isn't {}, or its end is missing.", purpose.a_name()))
        }
        _ => Error::failed(format!("Could not read the file: {error}"), "Try again."),
    })
}

/// Makes the signed part. `sign` gets the exact bytes to sign.
pub fn seal(purpose: Purpose, public: &[u8; 32], json: &[u8], sign: impl FnOnce(&[u8]) -> [u8; 64]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(START + json.len() + SIGNATURE);
    bytes.extend_from_slice(purpose.magic());
    bytes.extend_from_slice(&FORMAT.to_le_bytes());
    bytes.extend_from_slice(&crate::trust::key_id(public));
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(json);
    let signature = sign(&bytes);
    bytes.extend_from_slice(&signature);
    bytes
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Exactly `N` bytes as lowercase or uppercase hex digits.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}
