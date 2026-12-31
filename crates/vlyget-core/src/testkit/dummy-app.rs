//! An app for tests, compiled by `testkit::dummy_app`.
//!
//! Without arguments it makes a hidden window and stays until that's closed. It also starts a watchdog,
//! as Driftglass does. A file next to it called `stubborn` makes it ignore being asked to close.
//!   --watchdog PID   stays until PID is gone
//!   --restore FOLDER writes `restored.txt` in there
//!   --say ...        prints the rest, and ends with code 7
#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::process::Command;

#[repr(C)]
struct Class { style: u32, procedure: unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize, extra: [i32; 2], instance: *mut c_void, icon: *mut c_void, cursor: *mut c_void, brush: *mut c_void, menu: *const u16, name: *const u16 }

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: *mut c_void, menu: *mut c_void, instance: *mut c_void, data: *mut c_void) -> *mut c_void;
    fn DefWindowProcW(window: *mut c_void, message: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(message: *mut [u64; 8], window: *mut c_void, first: u32, last: u32) -> i32;
    fn DispatchMessageW(message: *const [u64; 8]) -> isize;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, time: u32) -> u32;
}

unsafe extern "system" fn procedure(window: *mut c_void, message: u32, w: usize, l: isize) -> isize {
    if message == 0x10 { // WM_CLOSE
        let is_stubborn = std::env::current_exe().unwrap().with_file_name("stubborn").exists();
        if !is_stubborn { std::process::exit(0) }
        return 0;
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap();
    match arguments.first().map(String::as_str) {
        Some("--watchdog") => unsafe {
            let process = OpenProcess(0x0010_0000, 0, arguments[1].parse().unwrap());
            if !process.is_null() { WaitForSingleObject(process, u32::MAX); }
        },
        Some("--restore") => std::fs::write(std::path::Path::new(&arguments[1]).join("restored.txt"), "yes").unwrap(),
        Some("--say") => {
            print!("{}", arguments[1..].join("|"));
            std::process::exit(7);
        }
        _ => unsafe {
            Command::new(&exe).args(["--watchdog", &std::process::id().to_string()]).current_dir(std::env::temp_dir()).spawn().unwrap();
            let name: Vec<u16> = "VlyGetDummy\0".encode_utf16().collect();
            let none = std::ptr::null_mut();
            RegisterClassW(&Class { style: 0, procedure, extra: [0; 2], instance: none, icon: none, cursor: none, brush: none, menu: std::ptr::null(), name: name.as_ptr() });
            CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 10, 10, none, none, none, none);
            let mut message = [0; 8];
            while GetMessageW(&mut message, none, 0, 0) > 0 { DispatchMessageW(&message); }
        },
    }
}
