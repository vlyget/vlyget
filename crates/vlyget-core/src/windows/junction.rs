//! Directory junctions: folders that lead to another one. Unlike symbolic links, anyone can make them.

use super::wide;
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
use windows::core::PCWSTR;

const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;

/// Points `path` to `target`, whether or not it's a junction already. NTFS changes an existing one in a
/// single step, so there's no moment at which it leads nowhere.
pub fn set(path: &Path, target: &Path) -> io::Result<()> {
    let target = std::path::absolute(target)?;
    if !target.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} isn't a folder", target.display())));
    }
    set_anyway(path, &target)
}

/// Also if there's nothing at `target` yet.
pub fn set_anyway(path: &Path, target: &Path) -> io::Result<()> {
    let is_new = match std::fs::symlink_metadata(path) {
        Ok(data) if data.file_type().is_symlink() => false,
        Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "there's an ordinary file or folder there")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => return Err(error),
    };
    if is_new {
        std::fs::create_dir(path)?;
    }
    let result = point(path, target);
    if result.is_err() && is_new {
        let _ = std::fs::remove_dir(path);
    }
    result
}

fn point(path: &Path, target: &Path) -> io::Result<()> {
    let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
    let real: Vec<u16> = "\\??\\".encode_utf16().chain(shown.iter().copied()).collect();
    let (real_size, shown_size) = (real.len() as u16 * 2, shown.len() as u16 * 2);
    // REPARSE_DATA_BUFFER, which the windows crate doesn't have.
    let mut buffer = Vec::new();
    buffer.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buffer.extend_from_slice(&(8 + real_size + 2 + shown_size + 2).to_le_bytes());
    for number in [0, 0, real_size, real_size + 2, shown_size] {
        buffer.extend_from_slice(&number.to_le_bytes()); // reserved, then where each name is
    }
    for unit in real.iter().chain(&[0]).chain(&shown).chain(&[0]) {
        buffer.extend_from_slice(&unit.to_le_bytes());
    }
    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide(path).as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )?;
        let result = control(handle, &buffer);
        let _ = CloseHandle(handle);
        result
    }
}

unsafe fn control(handle: HANDLE, buffer: &[u8]) -> io::Result<()> {
    let mut returned = 0;
    let input = Some(buffer.as_ptr().cast::<c_void>());
    unsafe {
        DeviceIoControl(handle, FSCTL_SET_REPARSE_POINT, input, buffer.len() as u32, None, 0, Some(&mut returned), None)
    }?;
    Ok(())
}

/// None if it isn't one.
pub fn target(path: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(path).ok()?;
    let text = target.to_string_lossy();
    Some(text.strip_prefix("\\\\?\\").or(text.strip_prefix("\\??\\")).map_or(target.clone(), PathBuf::from))
}

/// Only the junction. What it leads to stays.
pub fn remove(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(data) if data.file_type().is_symlink() => std::fs::remove_dir(path),
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidInput, "that isn't a junction")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn can_be_made_moved_and_removed() {
        let folder = crate::testkit::Folder::new("junction Ünï 日本");
        let (one, two, link) = (folder.join("1"), folder.join("2"), folder.join("current"));
        for path in [&one, &two] {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("name"), path.to_str().unwrap()).unwrap();
        }
        for path in [&one, &two, &one] {
            super::set(&link, path).unwrap();
            assert_eq!(super::target(&link).unwrap(), *path);
            assert_eq!(std::fs::read_to_string(link.join("name")).unwrap(), path.to_str().unwrap());
        }
        assert!(super::set(&link, &folder.join("missing")).is_err());
        assert!(super::set(&two, &one).is_err(), "that's an ordinary folder");
        assert!(super::remove(&two).is_err() && two.join("name").exists());
        super::remove(&link).unwrap();
        assert!(!link.exists() && one.join("name").exists());
    }
}
