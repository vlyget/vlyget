//! What a terminal command of an app is. A copy of this is called `<command>.exe`, and `<command>.launch`
//! next to it has the path of the program to run.
//!
//! An `.exe` instead of a `.cmd`, because those change some arguments and ask questions after Ctrl+C.

use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

/// The program gets Ctrl+C as well, and decides what it means. This only has to stay.
unsafe extern "system" fn ignore(_: u32) -> i32 {
    1
}

/// Everything after our own name, exactly as it was typed.
fn arguments() -> String {
    let line = unsafe {
        let start = GetCommandLineW();
        let length = (0..).take_while(|&index| *start.add(index) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
    };
    let mut is_quoted = false;
    let end = line.find(|c| {
        is_quoted ^= c == '"';
        !is_quoted && (c == ' ' || c == '\t')
    });
    end.map_or(String::new(), |end| line[end..].trim_start().to_string())
}

fn run() -> Result<ExitCode, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let list = exe.with_extension("launch");
    let target =
        std::fs::read_to_string(&list).map_err(|error| format!("Could not read {}: {error}", list.display()))?;
    let mut command = Command::new(&target);
    let arguments = arguments();
    if !arguments.is_empty() {
        command.raw_arg(arguments);
    }
    unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start {target}: {error}\nTo see what's wrong with it, run: vlyget list"))?;
    if !vlyget_core::windows::process::is_console(target.as_ref()) {
        return Ok(ExitCode::SUCCESS); // it has its own window, so the terminal doesn't wait for it
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    // An exit code has 32 bits, and ExitCode only 8.
    std::process::exit(status.code().unwrap_or(1));
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
