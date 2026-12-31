//! Finding the processes of an app, and asking them to close.

use super::wide;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PWSTR, s, w};

const LOOK_AGAIN: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub path: PathBuf,
    /// What came after the program's name. Empty if Windows doesn't tell.
    pub arguments: String,
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Handle> {
    unsafe { OpenProcess(access, false, pid) }.ok().map(Handle)
}

/// Every other process whose program is somewhere in `folder`.
pub fn inside(folder: &Path) -> Vec<Process> {
    let own = std::process::id();
    all_inside(folder).into_iter().filter(|process| process.pid != own).collect()
}

/// The same, with this one.
pub fn all_inside(folder: &Path) -> Vec<Process> {
    // Windows gives the real path of a program, also if it was started through a junction.
    let Ok(folder) = std::fs::canonicalize(folder) else { return Vec::new() };
    let folder = crate::names::fold(folder.to_string_lossy().trim_start_matches("\\\\?\\")) + "\\";
    let is_inside = |path: &Path| crate::names::fold(&path.to_string_lossy()).starts_with(&folder);
    let found = pids().into_iter().filter_map(|pid| {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let path = program(&process)?;
        is_inside(&path).then(|| Process { pid, path, arguments: arguments(&process).unwrap_or_default() })
    });
    found.collect()
}

fn pids() -> Vec<u32> {
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Handle) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = Process32FirstW(list.0, &mut entry);
        while found.is_ok() {
            all.push(entry.th32ProcessID);
            found = Process32NextW(list.0, &mut entry);
        }
    }
    all
}

fn program(process: &Handle) -> Option<PathBuf> {
    let mut path = vec![0u16; 1024];
    let mut length = path.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&path[..length as usize]).into())
}

/// Since Windows 8.1 this needs no access to the process' memory. It isn't in the headers, but is documented
/// under `NtQueryInformationProcess`.
fn arguments(process: &Handle) -> Option<String> {
    type Query = unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    unsafe {
        let query = GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, s!("NtQueryInformationProcess"))?;
        let query = std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(query);
        // A UNICODE_STRING, followed by its text.
        let mut data = vec![0usize; 9 << 10];
        let mut used = 0;
        let size = size_of_val(&data[..]) as u32;
        if query(process.0, PROCESS_COMMAND_LINE_INFORMATION, data.as_mut_ptr().cast(), size, &mut used) < 0 {
            return None;
        }
        let length = data[0] & 0xFFFF; // in bytes
        let text = data.as_ptr().cast::<u8>().add(size_of::<usize>() * 2).cast::<u16>();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, length / 2));
        let rest = match text.trim_start().strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map_or("", |(_, rest)| rest),
            None => text.split_once(' ').map_or("", |(_, rest)| rest),
        };
        Some(rest.trim().to_string())
    }
}

/// Asks all processes from `folder` to close, and waits for as long as `carry_on` says so. Gives back those that
/// are still there.
pub fn close(folder: &Path, time: Duration, carry_on: &mut dyn FnMut() -> bool) -> Vec<Process> {
    let start = Instant::now();
    // Hidden windows are often internal, and closing one can confuse an app. So those only get asked
    // if closing what's visible wasn't enough.
    let patience = time / 4;
    let mut asked = Vec::new();
    loop {
        let left = inside(folder);
        if left.is_empty() || start.elapsed() >= time || !carry_on() {
            return left;
        }
        for window in windows(&left, start.elapsed() >= patience) {
            if !asked.contains(&window.0) {
                asked.push(window.0);
                let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// Ends what's left. First those with a window, because a helper such as Driftglass' watchdog cleans
/// up once the app it watches is gone.
pub fn end(folder: &Path, time: Duration) -> Vec<Process> {
    let all = inside(folder);
    let with_window: Vec<&Process> =
        all.iter().filter(|p| !windows(std::slice::from_ref(*p), true).is_empty()).collect();
    if !with_window.is_empty() {
        with_window.iter().for_each(|process| terminate(process.pid));
        wait(folder, time);
    }
    inside(folder).iter().for_each(|process| terminate(process.pid));
    wait(folder, time)
}

fn wait(folder: &Path, time: Duration) -> Vec<Process> {
    let start = Instant::now();
    loop {
        let left = inside(folder);
        if left.is_empty() || start.elapsed() >= time {
            return left;
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

fn terminate(pid: u32) {
    if let Some(process) = open(pid, PROCESS_TERMINATE) {
        let _ = unsafe { TerminateProcess(process.0, 1) };
    }
}

/// The main windows of these processes.
fn windows(of: &[Process], also_hidden: bool) -> Vec<HWND> {
    struct Search<'a> {
        of: &'a [Process],
        also_hidden: bool,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        let is_owned = unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
        let is_shown = search.also_hidden || unsafe { IsWindowVisible(window) }.as_bool();
        if search.of.iter().any(|process| process.pid == pid) && !is_owned && is_shown {
            search.found.push(window);
        }
        true.into()
    }
    let mut search = Search { of, also_hidden, found: Vec::new() };
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
    search.found
}

/// Waits for one process, for example the VlyGet that started this one.
pub fn wait_for(pid: u32, time: Duration) -> bool {
    match open(pid, PROCESS_SYNCHRONIZE) {
        Some(process) => unsafe { WaitForSingleObject(process.0, time.as_millis() as u32) == WAIT_OBJECT_0 },
        None => true,
    }
}

/// Starts a program that carries on without us.
pub fn start(program: &Path, arguments: &[&str]) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.creation_flags((DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP).0);
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command.spawn().map(|_| ())
}

/// Runs a program and waits for it. None if it took too long, and was stopped.
pub fn run(program: &Path, arguments: &[String], time: Duration) -> std::io::Result<Option<i32>> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.creation_flags(CREATE_NO_WINDOW.0);
    // Not in the app's folder, because a folder that's in use can't be moved.
    let mut child = command.current_dir(std::env::temp_dir()).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status.code().unwrap_or(-1)));
        }
        if start.elapsed() >= time {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// Whether a program is for the terminal. False if it has windows of its own, or can't be read.
pub fn is_console(program: &Path) -> bool {
    let read = || -> Option<u16> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(program).ok()?;
        let mut start = [0u8; 64];
        file.read_exact(&mut start).ok()?;
        let at = u32::from_le_bytes(start[60..64].try_into().ok()?);
        file.seek(SeekFrom::Start(u64::from(at))).ok()?;
        let mut header = [0u8; 96];
        file.read_exact(&mut header).ok()?;
        (header.starts_with(b"PE\0\0")).then(|| u16::from_le_bytes([header[92], header[93]]))
    };
    read() == Some(3)
}

/// Whether Windows would find another program with this name before ours, which is last on the PATH.
pub fn on_path(name: &str, except: &Path) -> Option<PathBuf> {
    use windows::Win32::Storage::FileSystem::SearchPathW;
    let mut path = vec![0u16; 1024];
    let name = wide(name);
    let length = unsafe { SearchPathW(None, windows::core::PCWSTR(name.as_ptr()), w!(".exe"), Some(&mut path), None) };
    let found = PathBuf::from(String::from_utf16_lossy(path.get(..length as usize)?));
    (length > 0 && !found.starts_with(except)).then_some(found)
}
