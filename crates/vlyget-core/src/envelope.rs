//! How a package starts: a piece of JSON with its own checksum. See docs/format.md.
//!
//! The checksum finds damage. It doesn't say who made the file, because anyone can make one.

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read};

pub const MAGIC: &[u8; 6] = b"VLYPKG";
pub const FORMAT: u16 = 1;
/// Magic, format version, length and SHA-256.
pub const START: usize = 6 + 2 + 4 + 32;
/// Of the JSON.
pub const LARGEST_HEADER: usize = 1 << 20;

/// The JSON, and how many bytes all of this took.
pub fn open(from: &mut impl Read) -> Result<(Vec<u8>, u64)> {
    let mut start = [0; START];
    fill(from, &mut start)?;
    if start[..6] != MAGIC[..] {
        return Err(Error::damaged("This isn't a VlyGet package."));
    }
    let format = u16::from_le_bytes([start[6], start[7]]);
    if format != FORMAT {
        return Err(Error {
            next: "It needs a newer VlyGet.".into(),
            ..Error::damaged(format!("This file has format version {format}, which this VlyGet doesn't know."))
        });
    }
    let length = u32::from_le_bytes(start[8..12].try_into().expect("that's 4 bytes")) as usize;
    if length == 0 || length > LARGEST_HEADER {
        return Err(Error::damaged("This file is damaged: its header has an impossible size."));
    }
    let mut json = vec![0; length];
    fill(from, &mut json)?;
    if Sha256::digest(&json)[..] != start[12..] {
        return Err(Error::damaged("This file is damaged: its header isn't what it was when it was made."));
    }
    Ok((json, (START + length) as u64))
}

fn fill(from: &mut impl Read, into: &mut [u8]) -> Result<()> {
    from.read_exact(into).map_err(|error| match error.kind() {
        ErrorKind::UnexpectedEof => Error::damaged("This isn't a VlyGet package, or its end is missing."),
        _ => Error::failed(format!("Could not read the file: {error}"), "Try again."),
    })
}

pub fn seal(json: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(START + json.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&Sha256::digest(json));
    bytes.extend_from_slice(json);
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
