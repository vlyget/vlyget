//! The parts that talk to Windows. Everything unsafe is in here.

pub mod http;
pub mod junction;
pub mod process;
pub mod registry;
pub mod shortcut;
pub mod system;

/// UTF-16 with a terminator.
fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain([0]).collect()
}
