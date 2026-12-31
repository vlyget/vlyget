//! Downloads with Windows' own WinHTTP, which has the PC's proxy and certificates.
//!
//! From Driftglass' `src/http.rs` (MIT), changed to report progress, stop early and write to a file.

use crate::error::{Error, Kind, Result};
use std::ffi::c_void;
use std::io::Write;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

const TIMEOUT_MS: i32 = 15_000;

/// Closes itself. Declared in order, these close children before parents.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> windows::core::Result<Self> {
        if raw.is_null() { Err(windows::core::Error::from_thread()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Address<'a> {
    host: &'a str,
    port: u16,
    path: String,
    is_secure: bool,
}

fn read(url: &str) -> Option<Address<'_>> {
    crate::names::check_url("address", url).ok()?;
    let (rest, is_secure) = match url.strip_prefix("https://") {
        Some(rest) => (rest, true),
        None => (url.strip_prefix("http://")?, false), // only allowed for tests
    };
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(split);
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host, INTERNET_DEFAULT_HTTPS_PORT),
    };
    let path = path.split('#').next().unwrap_or_default();
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    Some(Address { host, port, path, is_secure })
}

/// Gets `url` into `to`. `progress` hears how many bytes there are so far, and stops it with false.
pub fn get(url: &str, most: u64, to: &mut impl Write, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    match fetch(url, most, to, progress)? {
        200 => Ok(()),
        status => {
            let host = read(url).map_or(url, |address| address.host);
            let what = format!("{host} answered {status} for {url}.");
            Err(Error::new(Kind::Network, what, "Check your internet connection and try again."))
        }
    }
}

/// The same, but with the answer's number. Only what comes with 200 is written.
pub fn fetch(url: &str, most: u64, to: &mut impl Write, progress: &mut dyn FnMut(u64) -> bool) -> Result<u32> {
    let network = |what: String| Error::new(Kind::Network, what, "Check your internet connection and try again.");
    let address = read(url).ok_or_else(|| network(format!("{url} isn't an address that VlyGet can use.")))?;
    let host = address.host;
    let failed = |error: windows::core::Error| {
        let reason = match error.code().0 as u32 & 0xFFFF {
            ERROR_WINHTTP_NAME_NOT_RESOLVED => "its address can't be found. This PC may be offline".to_string(),
            ERROR_WINHTTP_CANNOT_CONNECT => "it doesn't answer".to_string(),
            ERROR_WINHTTP_TIMEOUT => "it took too long".to_string(),
            ERROR_WINHTTP_SECURE_FAILURE => "its certificate isn't valid".to_string(),
            code => match error.message() {
                message if message.is_empty() => format!("Windows error {code}"),
                message => message.trim_end_matches('.').to_string(),
            },
        };
        network(format!("Could not reach {host}: {reason}."))
    };
    unsafe {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let agent = HSTRING::from(concat!("VlyGet/", env!("CARGO_PKG_VERSION")));
        let session = Handle::new(WinHttpOpen(&agent, access, PCWSTR::null(), PCWSTR::null(), 0)).map_err(failed)?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).map_err(failed)?;
        let connection = WinHttpConnect(session.0, &HSTRING::from(host), address.port, 0);
        let connection = Handle::new(connection).map_err(failed)?;
        // By default, WinHTTP doesn't follow a redirect from https:// to http://.
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(address.path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            if address.is_secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
        ))
        .map_err(failed)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;

        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(failed)?;
        if status != 200 {
            return Ok(status);
        }

        let (mut done, mut buffer) = (0, vec![0u8; 64 << 10]);
        loop {
            let mut count = 0;
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count).map_err(failed)?;
            if count == 0 {
                return Ok(status);
            }
            done += u64::from(count);
            if done > most {
                return Err(Error::damaged(format!("{url} is larger than it should be.")));
            }
            to.write_all(&buffer[..count as usize]).map_err(|error| {
                Error::failed(format!("Could not save the download: {error}"), "Check that the disk isn't full.")
            })?;
            if !progress(done) {
                return Err(crate::package::cancelled());
            }
        }
    }
}
