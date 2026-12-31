//! Where everything goes. Tests have all of it somewhere else.

use crate::error::{Doing, Result};
use crate::github::Repo;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

/// Where the catalog is.
pub const CATALOG_URL: &str = "https://raw.githubusercontent.com/vlyget/vlyget/master/catalog.json";
/// What answers which releases a repository has.
pub const GITHUB: &str = "https://api.github.com";
/// The installer of the newest version.
pub const INSTALLER_URL: &str = "https://github.com/vlyget/vlyget/releases/latest/download/install.ps1";
/// Whether this was built for tests, and so only works in a folder for them.
pub const IS_FOR_TESTS: bool = cfg!(feature = "test-hooks");
/// VlyGet is a package too.
pub const OWN_ID: &str = "vlyget";
pub const LAUNCHER: &str = "vlyget-launcher.exe";
/// What opens a `.vly`.
pub const WINDOW: &str = "vlyget-window.exe";

pub fn own_repo() -> Repo {
    Repo { owner: "vlyget".into(), name: "vlyget".into() }
}

#[derive(Debug, Clone)]
pub struct Places {
    /// `%LOCALAPPDATA%\VlyGet`
    pub root: PathBuf,
    /// The user's own part of the Start menu.
    pub programs: PathBuf,
    pub roaming: PathBuf,
    pub local: PathBuf,
    /// Comes before every key in HKEY_CURRENT_USER. Only tests have one.
    pub registry: String,
    /// Whether this is the real PC, and not a test.
    pub is_real: bool,
    pub catalog_url: String,
    pub github: String,
    /// This VlyGet, for Windows' list of installed apps if no VlyGet is installed.
    pub exe: PathBuf,
}

fn known(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).doing(|| "find your folders".into())?;
        let path = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Ok(path.into())
    }
}

impl Places {
    /// The real ones, except in a build for tests. Those only work in a folder of their own, so that running
    /// one by mistake can't touch what's really installed.
    pub fn find() -> Result<Self> {
        #[cfg(feature = "test-hooks")]
        {
            let variable = |name: &str| {
                std::env::var(name).map_err(|_| {
                    let what = format!("This VlyGet was built for tests, and {name} isn't set.");
                    crate::Error::failed(what, "For an ordinary one, run: cargo build --release")
                })
            };
            let (folder, registry) = (variable("VLYGET_TEST_HOME")?, variable("VLYGET_TEST_REGISTRY")?);
            let exe = std::env::current_exe().doing(|| "find this program".into())?;
            let catalog_url = std::env::var("VLYGET_TEST_CATALOG").unwrap_or("http://127.0.0.1:1/".into());
            let github = std::env::var("VLYGET_TEST_GITHUB").unwrap_or("http://127.0.0.1:1".into());
            Ok(Self { exe, catalog_url, github, ..crate::testkit::places_in(folder.as_ref(), &registry) })
        }
        #[cfg(not(feature = "test-hooks"))]
        Self::real()
    }

    pub fn real() -> Result<Self> {
        let local = known(&FOLDERID_LocalAppData)?;
        Ok(Self {
            root: local.join("VlyGet"),
            programs: known(&FOLDERID_Programs)?,
            roaming: known(&FOLDERID_RoamingAppData)?,
            local,
            registry: String::new(),
            is_real: true,
            catalog_url: CATALOG_URL.into(),
            github: GITHUB.into(),
            exe: std::env::current_exe().doing(|| "find this program".into())?,
        })
    }

    pub fn app(&self, id: &str) -> PathBuf {
        self.root.join("apps").join(id)
    }
    pub fn current(&self, id: &str) -> PathBuf {
        self.app(id).join("current")
    }
    pub fn version(&self, id: &str, version: crate::Version) -> PathBuf {
        self.app(id).join(version.to_string())
    }
    /// The `.vly` of an app that updates itself.
    pub fn kept_package(&self, id: &str, version: crate::Version) -> PathBuf {
        self.app(id).join("packages").join(format!("{version}.vly"))
    }
    /// On the PATH.
    pub fn commands(&self) -> PathBuf {
        self.root.join("commands")
    }
    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }
    /// What an app left in its own folder that wasn't from its package.
    pub fn kept_files(&self, id: &str) -> PathBuf {
        self.root.join("kept").join(id)
    }
    pub fn record(&self) -> PathBuf {
        self.root.join("installed.json")
    }
    pub fn journal(&self) -> PathBuf {
        self.root.join("pending.json")
    }
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }
    /// The last good catalog.
    pub fn catalog(&self) -> PathBuf {
        self.root.join("catalog.json")
    }
    /// What GitHub said about the apps that are installed.
    pub fn releases(&self) -> PathBuf {
        self.root.join("releases.json")
    }
    pub fn lock(&self) -> PathBuf {
        self.root.join("lock")
    }

    pub fn key(&self, path: &str) -> String {
        format!("{}{path}", self.registry)
    }
    pub fn uninstall_keys(&self) -> String {
        self.key("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall")
    }
    pub fn uninstall_key(&self, id: &str) -> String {
        format!("{}\\VlyGet.{id}", self.uninstall_keys())
    }
    pub fn environment_key(&self) -> String {
        self.key("Environment")
    }
    /// File types, for this user only.
    pub fn classes_key(&self, path: &str) -> String {
        self.key(&format!("Software\\Classes\\{path}"))
    }
    pub fn run_key(&self) -> String {
        self.key("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
    }

    /// What Windows should start to change something: the installed VlyGet, or else this one.
    pub fn vlyget(&self) -> PathBuf {
        let installed = self.current(OWN_ID).join("vlyget.exe");
        if installed.exists() { installed } else { self.exe.clone() }
    }

    /// What the launchers in the commands folder are copies of.
    pub fn launcher(&self) -> PathBuf {
        let beside = |exe: &Path| exe.with_file_name(LAUNCHER);
        let installed = self.current(OWN_ID).join(LAUNCHER);
        if installed.exists() { installed } else { beside(&self.exe) }
    }
}
