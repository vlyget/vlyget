//! Shortcuts in the Start menu.

use super::wide;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
    STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{Interface, PCWSTR, Result};

/// COM on this thread for as long as this exists.
struct Com(bool);

impl Com {
    fn start() -> Self {
        // It fails if this thread already uses COM in another way, and that works too.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn write(path: &Path, target: &Path, description: &str) -> Result<()> {
    let _com = Com::start();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(PCWSTR(wide(target).as_ptr()))?;
        if let Some(folder) = target.parent() {
            link.SetWorkingDirectory(PCWSTR(wide(folder).as_ptr()))?;
        }
        link.SetDescription(PCWSTR(wide(description).as_ptr()))?;
        link.cast::<IPersistFile>()?.Save(PCWSTR(wide(path).as_ptr()), true)
    }
}

/// Where it leads. None if it can't be read.
pub fn target(path: &Path) -> Option<PathBuf> {
    let _com = Com::start();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(PCWSTR(wide(path).as_ptr()), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
        let end = target.iter().position(|&unit| unit == 0)?;
        (end > 0).then(|| String::from_utf16_lossy(&target[..end]).into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_where_it_leads() {
        let folder = crate::testkit::Folder::new("shortcut Größe 日本");
        let (path, target) = (folder.join("App ü.lnk"), folder.join("a b\\app.exe"));
        super::write(&path, &target, "An app").unwrap();
        assert_eq!(super::target(&path).unwrap(), target);
        assert!(super::target(&folder.join("missing.lnk")).is_none());
    }
}
