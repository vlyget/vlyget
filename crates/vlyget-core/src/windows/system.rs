//! About this PC, and about programs on it.

use super::wide;
use crate::Version;
use crate::header::Arch;
use std::path::Path;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{PCWSTR, w};

/// Such as 22631. Windows 11 starts at 22000.
pub fn build() -> u32 {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    // Unlike GetVersionEx, this doesn't depend on what our manifest says.
    let (mut text, mut size) = ([0u16; 16], 32u32);
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let into = Some(text.as_mut_ptr().cast());
    let result = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, into, Some(&mut size))
    };
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(0);
    if result.is_ok() { String::from_utf16_lossy(&text[..end]).parse().unwrap_or(0) } else { 0 }
}

/// Whether this PC can run programs for `arch`.
pub fn can_run(arch: Arch) -> bool {
    use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64};
    use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
    let (mut process, mut native) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    let is_known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.is_ok();
    match arch {
        Arch::X64 => true, // this program is x64 itself, or runs like one on ARM
        Arch::Arm64 => is_known && native == IMAGE_FILE_MACHINE_ARM64,
    }
}

/// For the user, on the drive with this folder.
pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide(folder).as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The version that a program says it has, if that's an ordinary one.
pub fn program_version(path: &Path) -> Option<Version> {
    let path = wide(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut info, mut length) = (std::ptr::null_mut(), 0);
        let is_there = VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut length).as_bool();
        if !is_there || info.is_null() || (length as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let info = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let (high, low) = (info.dwProductVersionMS, info.dwProductVersionLS);
        (low & 0xFFFF == 0).then_some(Version(high >> 16, high & 0xFFFF, low >> 16))
    }
}

/// Tells open windows, such as Explorer, that the PATH changed. New terminals then have it.
pub fn environment_changed() {
    let name = w!("Environment");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(name.0 as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}

/// Tells Explorer that file types changed, so that it shows the right icons.
pub fn file_types_changed() {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Whether Windows opened a console only for this program. It closes as soon as the program ends.
pub fn owns_console() -> bool {
    use windows::Win32::System::Console::GetConsoleProcessList;
    unsafe { GetConsoleProcessList(&mut [0; 2]) == 1 }
}
