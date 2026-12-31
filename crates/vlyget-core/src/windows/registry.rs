//! The current user's registry, byte for byte.

use super::wide;
use serde::{Deserialize, Serialize};
use std::io;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

/// A value as it's stored, so that putting it back changes nothing about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    pub kind: u32,
    pub data: Vec<u8>,
}

impl Value {
    pub fn text(text: &str) -> Self {
        Self::of_kind(REG_SZ, text)
    }
    /// Text in which Windows fills in variables such as `%USERPROFILE%`.
    pub fn expanding(text: &str) -> Self {
        Self::of_kind(REG_EXPAND_SZ, text)
    }
    fn of_kind(kind: REG_VALUE_TYPE, text: &str) -> Self {
        Self { kind: kind.0, data: wide(text).iter().flat_map(|unit| unit.to_le_bytes()).collect() }
    }
    pub fn number(number: u32) -> Self {
        Self { kind: REG_DWORD.0, data: number.to_le_bytes().to_vec() }
    }
    /// None if it isn't text, or isn't valid text.
    pub fn as_text(&self) -> Option<String> {
        if self.kind != REG_SZ.0 && self.kind != REG_EXPAND_SZ.0 || !self.data.len().is_multiple_of(2) {
            return None;
        }
        let units: Vec<u16> = self.data.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
        String::from_utf16(&units[..end]).ok()
    }
    pub fn is_expanding(&self) -> bool {
        self.kind == REG_EXPAND_SZ.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hive {
    User,
    /// Only for looking.
    Machine,
    /// The part for 32-bit programs. Only for looking.
    Machine32,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn result(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(code.0 as i32)) }
}

/// None if it doesn't exist.
fn open(hive: Hive, path: &str) -> io::Result<Option<Key>> {
    let (root, view) = match hive {
        Hive::User => (HKEY_CURRENT_USER, KEY_READ),
        Hive::Machine => (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        Hive::Machine32 => (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
    };
    let mut key = HKEY::default();
    match unsafe { RegOpenKeyExW(root, PCWSTR(wide(path).as_ptr()), None, view, &mut key) } {
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => result(code).map(|()| Some(Key(key))),
    }
}

pub fn exists(path: &str) -> bool {
    open(Hive::User, path).is_ok_and(|key| key.is_some())
}

pub fn read(path: &str, name: &str) -> io::Result<Option<Value>> {
    read_from(Hive::User, path, name)
}

pub fn read_from(hive: Hive, path: &str, name: &str) -> io::Result<Option<Value>> {
    let Some(key) = open(hive, path)? else { return Ok(None) };
    let name = wide(name);
    let mut data = vec![0u8; 1024];
    loop {
        let (mut kind, mut size) = (REG_VALUE_TYPE::default(), data.len() as u32);
        let (name, into) = (PCWSTR(name.as_ptr()), Some(data.as_mut_ptr()));
        match unsafe { RegQueryValueExW(key.0, name, None, Some(&mut kind), into, Some(&mut size)) } {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            ERROR_MORE_DATA => data.resize(size as usize + 64, 0),
            code => {
                result(code)?;
                data.truncate(size as usize);
                return Ok(Some(Value { kind: kind.0, data }));
            }
        }
    }
}

/// None if the key doesn't exist.
pub fn values(path: &str) -> io::Result<Option<Vec<(String, Value)>>> {
    let Some(key) = open(Hive::User, path)? else { return Ok(None) };
    let mut all = Vec::new();
    for index in 0.. {
        let mut name = vec![0u16; 16384]; // the longest that there can be
        let mut length = name.len() as u32;
        let code =
            unsafe { RegEnumValueW(key.0, index, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) };
        if code == ERROR_NO_MORE_ITEMS {
            break;
        }
        result(code)?;
        let name = String::from_utf16_lossy(&name[..length as usize]);
        if let Some(value) = read(path, &name)? {
            all.push((name, value));
        }
    }
    Ok(Some(all))
}

pub fn subkeys(hive: Hive, path: &str) -> io::Result<Vec<String>> {
    let Some(key) = open(hive, path)? else { return Ok(Vec::new()) };
    let mut all = Vec::new();
    for index in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let code =
            unsafe { RegEnumKeyExW(key.0, index, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) };
        if code == ERROR_NO_MORE_ITEMS {
            break;
        }
        result(code)?;
        all.push(String::from_utf16_lossy(&name[..length as usize]));
    }
    Ok(all)
}

/// Makes the key if there isn't one.
pub fn write(path: &str, name: &str, value: &Value) -> io::Result<()> {
    let (path, name) = (wide(path), wide(name));
    let data = Some(value.data.as_ptr().cast());
    result(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            value.kind,
            data,
            value.data.len() as u32,
        )
    })
}

pub fn delete_value(path: &str, name: &str) -> io::Result<()> {
    let (path, name) = (wide(path), wide(name));
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr())) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => result(code),
    }
}

/// With everything in it.
pub fn delete_key(path: &str) -> io::Result<()> {
    // The parts that this would delete by mistake are far too important.
    if path.trim_matches('\\').matches('\\').count() < 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(path).as_ptr())) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => result(code),
    }
}
