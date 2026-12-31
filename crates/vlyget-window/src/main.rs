//! Opens a `.vly` file in one small window. Nothing is installed until a button is pressed.
#![windows_subsystem = "windows"]

mod color;
mod page;
mod picture;
mod view;
mod worker;

use std::path::PathBuf;
use vlyget_core::{Error, Kind, Places, VlyGet};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, w};

fn main() {
    let run = || -> Result<(), Error> {
        let path = std::env::args_os().nth(1).map(PathBuf::from);
        let path = path.ok_or_else(|| {
            Error::new(Kind::Usage, "This opens .vly files.", "Double-click one to see what's in it and install it.")
        })?;
        let vlyget = VlyGet::new(Places::find()?);
        view::run(vlyget, &path)
            .map_err(|error| Error::failed(format!("The window can't be opened: {}", error.message()), "Try again."))
    };
    if let Err(error) = run() {
        let text = HSTRING::from(format!("{}\n\n{}", error.what, error.next));
        unsafe { MessageBoxW(None, &text, w!("VlyGet"), MB_ICONERROR) };
    }
}
