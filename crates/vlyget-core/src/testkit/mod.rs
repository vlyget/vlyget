//! Helpers for tests, here and in the other crates. Never in a release.

use crate::catalog::{Catalog, Listed, Release};
use crate::header::{FileEntry, Header, Manifest};
use crate::package::{self, hash};
use crate::places::{LAUNCHER, Places};
use crate::time::{DAY, Time};
use crate::trust::{Purpose, TrustedKey};
use crate::version::Version;
use crate::windows::{process, registry};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Private keys that everyone can see. `test-keys.txt` has the public ones.
pub const PACKAGE_KEY: [u8; 32] = *b"VlyGet TEST ONLY package key 1!!";
pub const SECOND_PACKAGE_KEY: [u8; 32] = *b"VlyGet TEST ONLY package key 2!!";
pub const CATALOG_KEY: [u8; 32] = *b"VlyGet TEST ONLY catalog key 1!!";

pub fn public(private: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(private).verifying_key().to_bytes()
}

pub fn sign(private: &[u8; 32], bytes: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(private).sign(bytes).to_bytes()
}

/// A temporary folder, a registry key of its own, and whatever runs from in there. All gone afterwards.
pub struct Folder {
    pub path: PathBuf,
    registry: String,
}

impl Folder {
    pub fn new(name: &str) -> Self {
        let name = format!("vlyget-test {name} {}", crate::transaction::new_name());
        let path = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(&path).unwrap();
        // The real path, not a short one such as C:\Users\RUNNER~1.
        let path = std::fs::canonicalize(path).unwrap();
        let path = path.to_str().unwrap().trim_start_matches("\\\\?\\").into();
        Self { path, registry: format!("Software\\VlyGetTest\\{name}\\") }
    }

    /// Everything that VlyGet uses, but in here.
    pub fn places(&self) -> Places {
        places_in(&self.path, &self.registry)
    }

    pub fn registry(&self) -> &str {
        &self.registry
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Looking at every process takes a moment, and most tests don't install anything.
        if self.path.join("Local").exists() {
            process::end(&self.path, Duration::from_secs(5));
        }
        let _ = crate::transaction::remove(&self.path);
        let _ = registry::delete_key(self.registry.trim_end_matches('\\'));
    }
}

pub fn places_in(folder: &Path, registry: &str) -> Places {
    let local = folder.join("Local");
    Places {
        root: local.join("VlyGet"),
        programs: folder.join("Start Menu"),
        roaming: folder.join("Roaming"),
        local,
        registry: registry.into(),
        is_real: false,
        catalog_url: "http://127.0.0.1:1/".into(), // where nothing answers
        exe: folder.join("tools").join("vlyget.exe"),
    }
}

/// The folders that Windows always has, and a stand-in for the launcher.
pub fn prepare(places: &Places) {
    for folder in [&places.programs, &places.roaming, &places.local, &places.exe.parent().unwrap().into()] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let launcher = places.exe.with_file_name(LAUNCHER);
    if !launcher.exists() {
        std::fs::write(launcher, "the launcher").unwrap();
    }
}

/// A small app with a window that nobody sees. What it does is at the top of `dummy-app.rs`.
pub fn dummy_app(version: Version) -> Vec<u8> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _lock = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let source = include_str!("dummy-app.rs");
    let name = &hash(source.as_bytes()).unwrap()[..16];
    let folder = std::env::temp_dir().join("vlyget-test-dummy");
    let base = folder.join(format!("{name}.exe"));
    if !base.exists() {
        std::fs::create_dir_all(&folder).unwrap();
        // Several test programs can do this at once, so each has its own files.
        let own = folder.join(format!("{}", std::process::id()));
        std::fs::create_dir_all(&own).unwrap();
        let (code, exe) = (own.join("dummy.rs"), own.join("dummy.exe"));
        std::fs::write(&code, source).unwrap();
        let output = Command::new("rustc")
            .args(["--edition", "2024", "-O", "-C", "strip=symbols", "-o"])
            .arg(&exe)
            .arg(&code)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let _ = std::fs::rename(&exe, &base);
        let _ = std::fs::remove_dir_all(own);
    }
    let copy = folder.join(format!("{}.exe", crate::transaction::new_name()));
    std::fs::copy(&base, &copy).unwrap();
    crate::record::retry(|| set_version(&copy, version)).unwrap();
    let bytes = crate::record::retry(|| std::fs::read(&copy)).unwrap();
    let _ = std::fs::remove_file(copy);
    bytes
}

/// Gives a program a version resource with only the numbers.
fn set_version(path: &Path, version: Version) -> std::io::Result<()> {
    use windows::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW};
    use windows::core::{HSTRING, PCWSTR};
    let mut data: Vec<u8> = Vec::new();
    for number in [92u16, 52, 0] {
        data.extend_from_slice(&number.to_le_bytes());
    }
    "VS_VERSION_INFO\0".encode_utf16().for_each(|unit| data.extend_from_slice(&unit.to_le_bytes()));
    data.resize(40, 0);
    let (high, low) = (version.0 << 16 | version.1, version.2 << 16);
    for number in [0xFEEF_04BDu32, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0] {
        data.extend_from_slice(&number.to_le_bytes());
    }
    unsafe {
        let update = BeginUpdateResourceW(&HSTRING::from(path), false)?;
        let id = |number: usize| PCWSTR(number as *const u16);
        UpdateResourceW(update, id(16), id(1), 0, Some(data.as_ptr().cast()), data.len() as u32)?;
        EndUpdateResourceW(update, false)?;
    }
    Ok(())
}

/// The details of an app called `id`, for changing something about them.
pub fn details(id: &str, version: Version) -> serde_json::Value {
    serde_json::json!({
        "schema": 1, "id": id, "name": format!("Dummy {id}"), "version": version, "description": "An app for tests",
        "license": "MIT", "homepage": "https://example.com/dummy", "files": ["app.exe"], "run": "app.exe",
        "arch": "x64", "minWindows": "10", "shortcut": true, "changes": ["Writes a small file"],
    })
}

/// A header with the right sizes, and the packed files that go with it.
pub fn header(details: &serde_json::Value, files: &[(&str, &[u8])]) -> (Header, Vec<Vec<u8>>) {
    let manifest = Manifest::read(details.to_string().as_bytes(), None).unwrap();
    let packed: Vec<Vec<u8>> = files.iter().map(|(_, bytes)| package::pack(bytes).unwrap()).collect();
    let entries = files.iter().zip(&packed).map(|((path, bytes), packed)| FileEntry {
        path: (*path).into(),
        size: bytes.len() as u64,
        packed: packed.len() as u64,
        sha256: hash(*bytes).unwrap(),
    });
    let entries: Vec<FileEntry> = entries.collect();
    let mut json = serde_json::to_value(&manifest).unwrap();
    json["files"] = serde_json::to_value(entries).unwrap();
    (serde_json::from_value(json).unwrap(), packed)
}

/// Signs whatever it gets, so that tests can also make packages that VlyGet has to refuse.
pub fn seal(header: &[u8], files: &[Vec<u8>], private: &[u8; 32]) -> Vec<u8> {
    let mut bytes = crate::envelope::seal(Purpose::Package, &public(private), header, |bytes| sign(private, bytes));
    files.iter().for_each(|file| bytes.extend_from_slice(file));
    bytes
}

/// A good package.
pub fn package(details: &serde_json::Value, files: &[(&str, &[u8])]) -> Vec<u8> {
    let (header, packed) = header(details, files);
    let key = TrustedKey { purpose: Purpose::Package, public: public(&PACKAGE_KEY), owner: String::new() };
    package::write(&header, &packed, &key, |bytes| sign(&PACKAGE_KEY, bytes)).unwrap()
}

/// A web server on this PC, for as long as it exists. It has whatever was put in it.
pub struct Server {
    pub url: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let files = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        let shared = Arc::downgrade(&files);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (Ok(mut stream), Some(files)) = (stream, shared.upgrade()) else { return };
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|count| count == 1) {
                    request.push(byte[0]);
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().trim_start_matches('/');
                let found = files.lock().unwrap().get(path).cloned();
                let (status, body) = found.map_or(("404 Not Found", Vec::new()), |body| ("200 OK", body));
                let start = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(start.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { url, files }
    }

    /// Gives back its address.
    pub fn put(&self, name: &str, bytes: impl Into<Vec<u8>>) -> String {
        self.files.lock().unwrap().insert(name.into(), bytes.into());
        format!("{}{name}", self.url)
    }

    pub fn remove(&self, name: &str) {
        self.files.lock().unwrap().remove(name);
    }
}

/// An entry with these versions. Each has its address, its `.vly`, and why it was withdrawn if it was.
pub fn listed(id: &str, versions: &[(Version, &str, &[u8], Option<&str>)]) -> Listed {
    let mut releases: Vec<Release> = Vec::new();
    for (version, url, bytes, withdrawn) in versions {
        releases.push(Release {
            version: *version,
            url: (*url).into(),
            size: bytes.len() as u64,
            sha256: hash(*bytes).unwrap(),
            released: "2027-01-01".parse().unwrap(),
            exe: None,
            withdrawn: withdrawn.map(String::from),
        });
    }
    releases.sort_by_key(|release| std::cmp::Reverse(release.version));
    let mut app = Listed {
        id: id.into(),
        name: format!("Dummy {id}"),
        description: "An app for tests".into(),
        homepage: "https://example.com/dummy".into(),
        license: "MIT".into(),
        keywords: vec!["toy".into()],
        changes: Vec::new(),
        accent: None,
        latest: None,
        versions: releases,
    };
    app.latest = app.newest_good();
    app
}

/// Good for `days` from now, which can be in the past.
pub fn catalog(serial: u64, days: i64, apps: Vec<Listed>) -> Catalog {
    let expires = Time(Time::now().0 + days * DAY);
    Catalog { schema: 1, serial, created: Time(expires.0 - 90 * DAY), expires, apps }
}

pub fn sign_catalog(catalog: &Catalog, private: &[u8; 32]) -> Vec<u8> {
    let json = serde_json::to_vec(catalog).unwrap();
    crate::envelope::seal(Purpose::Catalog, &public(private), &json, |bytes| sign(private, bytes))
}

#[test]
fn the_list_has_these_keys() {
    let trust = crate::trust::Trust::read(include_str!("../../test-keys.txt")).unwrap();
    let expected =
        [(Purpose::Package, PACKAGE_KEY), (Purpose::Package, SECOND_PACKAGE_KEY), (Purpose::Catalog, CATALOG_KEY)];
    let expected = expected.map(|(purpose, private)| (purpose, public(&private)));
    let found: Vec<_> = trust.keys().iter().map(|key| (key.purpose, key.public)).collect();
    let lines = expected.map(|(purpose, public)| format!("{} {} TEST", purpose.name(), crate::envelope::hex(&public)));
    assert_eq!(found, expected, "it should have:\n{}", lines.join("\n"));
}
