//! Installing, updating, going back and removing, with small apps in temporary folders.

use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use vlyget_core::app::Actual;
use vlyget_core::install::{Options, Situation};
use vlyget_core::testkit::{self, Folder, details, dummy_app, package};
use vlyget_core::windows::registry::{self, Value};
use vlyget_core::windows::{junction, process, shortcut};
use vlyget_core::{Event, Kind, Observer, Package, Result, Silent, Version, VlyGet};

const V1: Version = Version(1, 0, 0);
const V2: Version = Version(2, 0, 0);
const V3: Version = Version(3, 0, 0);
const PLAIN: Options = Options { force: false, older: false, repair: false, keep_both: false, keep_apps: false };

struct Pc {
    folder: Folder,
    vlyget: VlyGet,
}

/// Remembers the warnings, and stops at a step.
#[derive(Default)]
struct Watch {
    warnings: Vec<String>,
    steps: usize,
    stop_at: Option<usize>,
}

impl Observer for Watch {
    fn event(&mut self, event: Event) {
        if let Event::Warning(text) = event {
            self.warnings.push(text);
        }
    }
    fn carry_on(&mut self) -> bool {
        self.steps += 1;
        self.stop_at != Some(self.steps)
    }
}

impl Pc {
    fn new(name: &str) -> Self {
        let folder = Folder::new(&format!("{name} Ünï 日本"));
        let places = folder.places();
        testkit::prepare(&places);
        let mut vlyget = VlyGet::new(places);
        vlyget.close_time = Duration::from_secs(4);
        Self { vlyget, folder }
    }

    /// A package with a real program in it.
    fn make(&self, version: Version, change: impl FnOnce(&mut Json)) -> Package {
        let mut details = details("app", version);
        details["files"] = json!(["app.exe", "data/version.txt"]);
        change(&mut details);
        let text = version.to_string();
        let bytes = package(&details, &[("app.exe", &dummy_app(version)), ("data/version.txt", text.as_bytes())]);
        let path = self.folder.join(format!("app {version} {}.vly", vlyget_core::transaction::new_name()));
        std::fs::write(&path, bytes).unwrap();
        self.vlyget.open(&path).unwrap()
    }

    fn install(&self, version: Version) {
        self.vlyget.install(&self.make(version, |_| {}), PLAIN, &mut Silent).unwrap();
    }

    fn active(&self) -> String {
        std::fs::read_to_string(self.current().join("data/version.txt")).unwrap()
    }
    fn current(&self) -> PathBuf {
        self.vlyget.places.current("app")
    }
    fn program(&self) -> PathBuf {
        self.current().join("app.exe")
    }
    fn versions(&self) -> Vec<String> {
        let mut all: Vec<_> = std::fs::read_dir(self.vlyget.places.app("app"))
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.parse::<Version>().is_ok())
            .collect();
        all.sort();
        all
    }

    /// As Driftglass' own updater does it.
    fn update_itself(&self, to: Version) {
        let (exe, old) = (self.program(), self.current().join("app.old-1.0.0.exe"));
        std::fs::rename(&exe, old).unwrap();
        std::fs::write(&exe, dummy_app(to)).unwrap();
    }

    fn start(&self) {
        process::start(&self.program(), &[]).unwrap();
        self.wait_for(2); // with its watchdog
    }
    fn running(&self) -> Vec<process::Process> {
        process::inside(&self.vlyget.places.app("app"))
    }
    fn wait_for(&self, count: usize) {
        let start = Instant::now();
        while self.running().len() != count {
            assert!(start.elapsed() < Duration::from_secs(10), "{:?}", self.running());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Everything that installing could have changed, to compare.
    fn everything(&self) -> BTreeMap<String, String> {
        fn look(folder: &Path, all: &mut BTreeMap<String, String>) {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                let name = path.to_string_lossy().into_owned();
                if kind.is_symlink() {
                    all.insert(name, junction::target(&path).unwrap().to_string_lossy().into_owned());
                } else if kind.is_dir() {
                    all.insert(name, String::new());
                    look(&path, all);
                } else if !["lock", "installed.json.bak"].contains(&&*entry.file_name().to_string_lossy()) {
                    all.insert(name, vlyget_core::package::hash_file(&path).unwrap());
                }
            }
        }
        let mut all = BTreeMap::new();
        look(&self.vlyget.places.root, &mut all);
        look(&self.vlyget.places.programs, &mut all);
        for key in [self.vlyget.places.environment_key(), self.vlyget.places.uninstall_key("app")] {
            for (name, value) in registry::values(&key).unwrap().unwrap_or_default() {
                all.insert(format!("{key}\\{name}"), format!("{value:?}"));
            }
        }
        let mut keys = vec![self.vlyget.places.classes_key("").trim_end_matches('\\').to_string()];
        while let Some(key) = keys.pop() {
            let Some(values) = registry::values(&key).unwrap() else { continue };
            all.insert(key.clone(), String::new());
            all.extend(values.into_iter().map(|(name, value)| (format!("{key}\\{name}"), format!("{value:?}"))));
            let inside = registry::subkeys(registry::Hive::User, &key).unwrap();
            keys.extend(inside.into_iter().map(|name| format!("{key}\\{name}")));
        }
        all
    }
}

/// Only shows what's different.
fn assert_same(now: BTreeMap<String, String>, before: &BTreeMap<String, String>, when: &str) {
    let extra: Vec<_> = now.iter().filter(|(name, value)| before.get(*name) != Some(value)).collect();
    let missing: Vec<_> = before.keys().filter(|name| !now.contains_key(*name)).collect();
    assert!(extra.is_empty() && missing.is_empty(), "{when}\nnew or changed: {extra:#?}\nmissing: {missing:#?}");
}

fn kind<T>(result: Result<T>) -> Kind {
    result.err().expect("it should have failed").kind
}

#[test]
fn installs_and_removes() {
    let pc = Pc::new("install");
    let places = &pc.vlyget.places;
    let before = pc.everything();
    let package = pc.make(V1, |_| {});
    assert_eq!(pc.vlyget.look(&package.header).unwrap().situation, Situation::New);
    assert_same(pc.everything(), &before, "looking changes nothing");
    pc.vlyget.install(&package, PLAIN, &mut Silent).unwrap();

    assert_eq!(junction::target(&pc.current()).unwrap(), places.version("app", V1));
    let link = places.programs.join("Dummy app.lnk");
    assert_eq!(shortcut::target(&link).unwrap(), pc.program());
    let entry = |name| registry::read(&places.uninstall_key("app"), name).unwrap().unwrap().as_text().unwrap();
    assert_eq!((entry("DisplayVersion"), entry("Publisher")), ("1.0.0".into(), "TEST".into()));
    assert!(entry("UninstallString").ends_with("vlyget.exe\" uninstall app"));
    assert!(entry("QuietUninstallString").ends_with("uninstall app --yes --quiet"));
    let list = pc.vlyget.list().unwrap();
    assert!(list.len() == 1 && list[0].actual == Actual::AsRecorded && list[0].version() == Some(V1));
    assert_eq!(kind(pc.vlyget.install(&package, PLAIN, &mut Silent)), Kind::Conflict);
    assert_eq!(kind(pc.vlyget.rollback("app", PLAIN, &mut Silent)), Kind::NotFound);
    assert_eq!(kind(pc.vlyget.uninstall("other", false, PLAIN, &mut Silent)), Kind::NotFound);

    pc.vlyget.uninstall("app", false, PLAIN, &mut Silent).unwrap();
    let left: Vec<_> = pc.everything().into_keys().filter(|name| !name.ends_with("installed.json")).collect();
    assert_eq!(left, before.into_keys().collect::<Vec<_>>());
    assert!(pc.vlyget.list().unwrap().is_empty() && !registry::exists(&places.uninstall_key("app")));
}

#[test]
fn updates_and_goes_back() {
    let pc = Pc::new("update");
    pc.install(V1);
    pc.install(V2);
    assert_eq!((pc.active(), pc.versions()), ("2.0.0".into(), vec!["1.0.0".into(), "2.0.0".into()]));
    pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    assert_eq!((pc.active(), pc.versions().len()), ("1.0.0".into(), 2));
    pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    assert_eq!(pc.active(), "2.0.0", "going back twice changes nothing");
    pc.install(V3);
    assert_eq!((pc.active(), pc.versions()), ("3.0.0".into(), vec!["2.0.0".into(), "3.0.0".into()]));

    let older = pc.make(V1, |_| {});
    assert_eq!(kind(pc.vlyget.install(&older, PLAIN, &mut Silent)), Kind::Conflict);
    pc.vlyget.install(&older, Options { older: true, ..PLAIN }, &mut Silent).unwrap();
    assert_eq!((pc.active(), pc.versions()), ("1.0.0".into(), vec!["1.0.0".into(), "3.0.0".into()]));
    // The version that's there already as the previous one.
    pc.install(V3);
    assert_eq!((pc.active(), pc.versions()), ("3.0.0".into(), vec!["1.0.0".into(), "3.0.0".into()]));
}

#[test]
fn going_back_needs_files_that_are_still_good() {
    let pc = Pc::new("damaged");
    pc.install(V1);
    pc.install(V2);
    std::fs::write(pc.vlyget.places.version("app", V1).join("data/version.txt"), "damaged").unwrap();
    assert_eq!(kind(pc.vlyget.rollback("app", PLAIN, &mut Silent)), Kind::Failed);
    assert_eq!(pc.active(), "2.0.0");

    std::fs::write(pc.program(), "damaged").unwrap();
    assert!(pc.vlyget.status("app").unwrap().is_damaged());
    let same = pc.make(V2, |_| {});
    let error = pc.vlyget.install(&same, PLAIN, &mut Silent).unwrap_err();
    assert!(error.what.contains("damaged"), "{error}");
    pc.vlyget.install(&same, Options { repair: true, ..PLAIN }, &mut Silent).unwrap();
    assert!(!pc.vlyget.status("app").unwrap().is_damaged());
    std::fs::remove_dir_all(pc.vlyget.places.version("app", V2)).unwrap();
    assert_eq!(pc.vlyget.status("app").unwrap().actual, Actual::Missing);
    pc.install(V3);
    assert_eq!(pc.active(), "3.0.0");
}

/// Stops at every step there is, and compares everything.
fn stops_everywhere(pc: &Pc, action: impl Fn(&mut Watch) -> Result<()>) {
    let before = pc.everything();
    for stop_at in 1.. {
        let mut watch = Watch { stop_at: Some(stop_at), ..Watch::default() };
        let result = action(&mut watch);
        if watch.steps < stop_at {
            result.unwrap();
            assert!(stop_at > 5, "there should be more steps than that");
            return;
        }
        let error = result.unwrap_err();
        assert!(error.kind == Kind::Cancelled && error.changed.is_none(), "step {stop_at}: {error}");
        assert_same(pc.everything(), &before, &format!("step {stop_at}"));
    }
}

fn with_everything(details: &mut Json) {
    details["updates"] = "self".into();
    details["setup"] = json!({ "commands": { "dummy": "app.exe" } });
}

#[test]
fn a_failed_step_changes_nothing() {
    let pc = Pc::new("failing");
    registry::write(&pc.vlyget.places.environment_key(), "Path", &Value::expanding("%USERPROFILE%\\bin;;C:\\x;"))
        .unwrap();
    let one = pc.make(V1, with_everything);
    stops_everywhere(&pc, |watch| pc.vlyget.install(&one, PLAIN, watch).map(|_| ()));
    let two = pc.make(V2, with_everything);
    stops_everywhere(&pc, |watch| pc.vlyget.install(&two, PLAIN, watch).map(|_| ()));
    pc.update_itself(Version(2, 5, 0));
    std::fs::write(pc.current().join("notes.txt"), "mine").unwrap();
    let three = pc.make(V3, |details| details["shortcut"] = false.into());
    stops_everywhere(&pc, |watch| pc.vlyget.install(&three, PLAIN, watch).map(|_| ()));
    stops_everywhere(&pc, |watch| pc.vlyget.rollback("app", PLAIN, watch).map(|_| ()));
    stops_everywhere(&pc, |watch| pc.vlyget.uninstall("app", false, PLAIN, watch).map(|_| ()));
}

#[test]
fn an_app_that_updated_itself() {
    let pc = Pc::new("itself");
    let make = |version| pc.make(version, |details| details["updates"] = "self".into());
    pc.vlyget.install(&make(V1), PLAIN, &mut Silent).unwrap();
    pc.update_itself(V2);
    let status = pc.vlyget.status("app").unwrap();
    assert_eq!((status.actual.clone(), status.version()), (Actual::UpdatedItself(V2), Some(V2)));

    // What's in the record would allow these.
    let between = make(Version(1, 5, 0));
    assert_eq!(pc.vlyget.look(&between.header).unwrap().situation, Situation::Older(V2));
    assert_eq!(kind(pc.vlyget.install(&between, PLAIN, &mut Silent)), Kind::Conflict);
    assert_eq!(pc.vlyget.look(&make(V2).header).unwrap().situation, Situation::Same);

    // Back to the original, which is only in the kept package.
    let program = || vlyget_core::package::hash_file(&pc.program()).unwrap();
    let hash = |version| vlyget_core::package::hash(&dummy_app(version)[..]).unwrap();
    let done = pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    assert_eq!((done.version, done.from, program()), (V1, Some(V2), hash(V1)));
    assert_eq!(pc.versions(), ["1.0.0", "2.0.0"]);
    // And to what it had made of itself.
    pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    assert_eq!((program(), pc.vlyget.status("app").unwrap().version()), (hash(V2), Some(V2)));
    let entry = registry::read(&pc.vlyget.places.uninstall_key("app"), "DisplayVersion").unwrap().unwrap();
    assert_eq!(entry.as_text().unwrap(), "2.0.0");

    // From there to a newer package and back.
    pc.update_itself(Version(2, 1, 0));
    pc.vlyget.install(&make(V3), PLAIN, &mut Silent).unwrap();
    assert_eq!(pc.versions(), ["2.1.0", "3.0.0"]);
    pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    assert_eq!(program(), hash(Version(2, 1, 0)));
}

#[test]
fn an_app_that_updated_itself_without_a_way_back() {
    let pc = Pc::new("no way back");
    let make = |version| pc.make(version, |details| details["updates"] = "self".into());
    pc.vlyget.install(&make(V1), PLAIN, &mut Silent).unwrap();
    pc.update_itself(V2);
    std::fs::write(pc.vlyget.places.kept_package("app", V1), "damaged").unwrap();
    let before = pc.everything();
    let error = pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap_err();
    assert!(error.kind == Kind::NotFound && error.what.contains("updated itself"), "{error}");
    assert_same(pc.everything(), &before, "it should have changed nothing");

    // A program that doesn't say which version it is could be a newer one.
    std::fs::write(pc.program(), "something else").unwrap();
    assert_eq!(pc.vlyget.look(&make(V3).header).unwrap().situation, Situation::Unknown);
    assert_eq!(kind(pc.vlyget.install(&make(V3), PLAIN, &mut Silent)), Kind::Conflict);
    pc.vlyget.install(&make(V3), Options { repair: true, ..PLAIN }, &mut Silent).unwrap();
    assert_eq!(pc.active(), "3.0.0");
}

#[test]
fn a_running_app_is_closed_and_opened_again() {
    let pc = Pc::new("running");
    let make = |version| pc.make(version, |details| details["helperArgs"] = json!(["--watchdog"]));
    pc.vlyget.install(&make(V1), PLAIN, &mut Silent).unwrap();
    pc.start();
    assert!(pc.vlyget.status("app").unwrap().is_running);
    let done = pc.vlyget.install(&make(V2), PLAIN, &mut Silent).unwrap();
    assert!(done.reopened);
    pc.wait_for(2);
    let folder = pc.vlyget.places.version("app", V2);
    assert!(pc.running().iter().all(|process| process.path.starts_with(&folder)), "{:?}", pc.running());

    // If it fails, the old one is opened again.
    let mut watch = Watch { stop_at: Some(8), ..Watch::default() };
    pc.vlyget.install(&make(V3), PLAIN, &mut watch).unwrap_err();
    pc.wait_for(2);
    pc.vlyget.uninstall("app", false, PLAIN, &mut Silent).unwrap();
    assert!(pc.running().is_empty());
}

#[test]
fn a_helper_alone_isnt_the_app() {
    let pc = Pc::new("helper");
    let make = |version| pc.make(version, |details| details["helperArgs"] = json!(["--watchdog"]));
    pc.vlyget.install(&make(V1), PLAIN, &mut Silent).unwrap();
    let mut watched =
        Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    process::start(&pc.program(), &["--watchdog", &watched.id().to_string()]).unwrap();
    pc.wait_for(1);
    let done = pc.vlyget.install(&make(V2), Options { force: true, ..PLAIN }, &mut Silent).unwrap();
    assert!(!done.reopened && pc.running().is_empty());
    watched.kill().unwrap();
    watched.wait().unwrap();
}

#[test]
fn an_app_that_doesnt_close() {
    let pc = Pc::new("stubborn");
    pc.install(V1);
    std::fs::write(pc.current().join("stubborn"), "").unwrap();
    pc.start();
    let two = pc.make(V2, |_| {});
    let error = pc.vlyget.install(&two, PLAIN, &mut Silent).unwrap_err();
    assert!(error.kind == Kind::AppRunning && error.next.contains("--force"), "{error}");
    assert_eq!((pc.active(), pc.running().len()), ("1.0.0".into(), 2));
    // Cancelling doesn't have to wait for it.
    let start = Instant::now();
    let steps = {
        let mut watch = Watch::default();
        pc.vlyget.install(&two, PLAIN, &mut watch).unwrap_err();
        watch.steps
    };
    let waited = start.elapsed();
    let start = Instant::now();
    let error =
        pc.vlyget.install(&two, PLAIN, &mut Watch { stop_at: Some(steps / 4), ..Watch::default() }).unwrap_err();
    assert!(error.kind == Kind::Cancelled && start.elapsed() < waited / 2, "{error}");
    pc.vlyget.install(&two, Options { force: true, ..PLAIN }, &mut Silent).unwrap();
    assert_eq!(pc.active(), "2.0.0");
}

#[test]
fn a_copy_from_somewhere_else() {
    let pc = Pc::new("outside");
    let key = format!("{}\\Dummy", pc.vlyget.places.uninstall_keys());
    registry::write(&key, "DisplayName", &Value::text("dummy APP")).unwrap();
    registry::write(&key, "DisplayVersion", &Value::text("0.9")).unwrap();
    let one = pc.make(V1, |_| {});
    let error = pc.vlyget.install(&one, PLAIN, &mut Silent).unwrap_err();
    assert!(
        error.kind == Kind::Conflict && error.what.contains("0.9") && error.next.contains("--keep-both"),
        "{error}"
    );
    pc.vlyget.install(&one, Options { keep_both: true, ..PLAIN }, &mut Silent).unwrap();
    assert!(registry::exists(&key));

    let pc = Pc::new("outside folder");
    let folder = pc.vlyget.places.local.join("Programs\\Dummy app");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("app.exe"), "").unwrap();
    assert_eq!(kind(pc.vlyget.install(&pc.make(V1, |_| {}), PLAIN, &mut Silent)), Kind::Conflict);
}

#[test]
fn commands_and_the_path() {
    let pc = Pc::new("commands");
    let places = &pc.vlyget.places;
    let path = || registry::read(&places.environment_key(), "Path").unwrap();
    let with = |id: &str, commands: Json| {
        let commands = commands.clone();
        let package = pc.make(V1, |details| {
            details["id"] = id.into();
            details["name"] = id.into();
            details["setup"] = json!({ "commands": commands });
        });
        pc.vlyget.install(&package, PLAIN, &mut Silent)
    };
    for old in [None, Some(Value::expanding("%USERPROFILE%\\bin;;\"C:\\a b\";")), Some(Value::text("C:\\é"))] {
        match &old {
            Some(old) => registry::write(&places.environment_key(), "Path", old).unwrap(),
            None => registry::delete_value(&places.environment_key(), "Path").unwrap(),
        }
        with("one", json!({ "dummy": "app.exe" })).unwrap();
        let (now, was) = (path().unwrap(), old.as_ref().and_then(Value::as_text).unwrap_or_default());
        assert!(now.as_text().unwrap().starts_with(&was) && now.as_text().unwrap().ends_with("\\VlyGet\\commands"));
        assert_eq!(now.is_expanding(), old.as_ref().is_none_or(Value::is_expanding));
        assert_eq!(kind(with("two", json!({ "dummy": "app.exe" }))), Kind::Conflict, "it's taken");
        with("two", json!({ "other": "app.exe" })).unwrap();
        assert_eq!(path().unwrap(), now, "it's there once");
        let launch = std::fs::read_to_string(places.commands().join("dummy.launch")).unwrap();
        assert_eq!(Path::new(&launch), places.current("one").join("app.exe"));

        pc.vlyget.uninstall("one", false, PLAIN, &mut Silent).unwrap();
        assert!(!places.commands().join("dummy.exe").exists() && places.commands().join("other.exe").exists());
        assert_eq!(path().unwrap(), now, "the other one still needs it");
        pc.vlyget.uninstall("two", false, PLAIN, &mut Silent).unwrap();
        let left = path().and_then(|path| path.as_text()).unwrap_or_default();
        assert_eq!(left.trim_end_matches(';'), was.trim_end_matches(';'));
    }

    // Someone who added it themselves keeps it.
    let own = Value::text(&format!("C:\\x;{}\\", places.commands().display()));
    registry::write(&places.environment_key(), "Path", &own).unwrap();
    with("one", json!({ "dummy": "app.exe" })).unwrap();
    pc.vlyget.uninstall("one", false, PLAIN, &mut Silent).unwrap();
    assert_eq!(path().unwrap(), own);

    std::fs::create_dir_all(places.commands()).unwrap();
    std::fs::write(places.commands().join("mine.exe"), "mine").unwrap();
    assert_eq!(kind(with("one", json!({ "mine": "app.exe" }))), Kind::Conflict);
    assert_eq!(std::fs::read(places.commands().join("mine.exe")).unwrap(), b"mine");
}

#[test]
fn what_someone_else_made_or_changed_stays() {
    let pc = Pc::new("theirs");
    let places = &pc.vlyget.places;
    let link = places.programs.join("Dummy app.lnk");
    let theirs = pc.folder.join("their app.exe");
    shortcut::write(&link, &theirs, "").unwrap();
    let mut watch = Watch::default();
    pc.vlyget.install(&pc.make(V1, |_| {}), PLAIN, &mut watch).unwrap();
    assert!(watch.warnings.iter().any(|warning| warning.contains("shortcut")), "{:?}", watch.warnings);
    assert_eq!(shortcut::target(&link).unwrap(), theirs);
    std::fs::remove_file(&link).unwrap();
    pc.install(V2);
    assert_eq!(shortcut::target(&link).unwrap(), pc.program());

    // The shortcut and the entry now lead somewhere else, and there's a file that isn't from the package.
    shortcut::write(&link, &theirs, "").unwrap();
    registry::write(&places.uninstall_key("app"), "InstallLocation", &Value::text("C:\\other")).unwrap();
    registry::write(&places.run_key(), "Dummy", &Value::text(&format!("\"{}\"", pc.program().display()))).unwrap();
    std::fs::create_dir(pc.current().join("saves")).unwrap();
    std::fs::write(pc.current().join("saves\\1.txt"), "mine").unwrap();
    let mut watch = Watch::default();
    let removed = pc.vlyget.uninstall("app", false, PLAIN, &mut watch).unwrap();
    assert_eq!(watch.warnings.len(), 4, "{:?}", watch.warnings);
    assert!(link.exists() && registry::exists(&places.uninstall_key("app")));
    assert!(registry::read(&places.run_key(), "Dummy").unwrap().is_some());
    assert_eq!(std::fs::read(places.kept_files("app").join("2.0.0\\saves\\1.txt")).unwrap(), b"mine");
    assert_eq!(removed.left, [places.kept_files("app")]);
}

#[test]
fn settings_stay_unless_they_should_go() {
    let pc = Pc::new("purge");
    let places = &pc.vlyget.places;
    let out = pc.folder.to_str().unwrap().to_string();
    let make = || {
        pc.make(V1, |details| {
            details["dataFolders"] = json!(["%APPDATA%\\Dummy", "%LOCALAPPDATA%\\Vendor/Dummy"]);
            details["beforeUninstall"] = json!(["--restore", out]);
        })
    };
    let (roaming, local) = (places.roaming.join("Dummy"), places.local.join("Vendor\\Dummy"));
    let elsewhere = pc.folder.join("elsewhere");
    for folder in [&roaming, &local, &elsewhere] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("settings.txt"), "").unwrap();
    }
    junction::set(&roaming.join("link"), &elsewhere).unwrap();
    pc.vlyget.install(&make(), PLAIN, &mut Silent).unwrap();
    let removed = pc.vlyget.uninstall("app", false, PLAIN, &mut Silent).unwrap();
    assert_eq!(removed.left, [roaming.clone(), local.clone()]);
    assert!(roaming.exists() && local.exists());
    assert!(pc.folder.join("restored.txt").exists(), "it could clean up");

    pc.vlyget.install(&make(), PLAIN, &mut Silent).unwrap();
    pc.vlyget.uninstall("app", true, PLAIN, &mut Silent).unwrap();
    assert!(!roaming.exists() && !local.exists() && places.local.join("Vendor").exists());
    assert!(elsewhere.join("settings.txt").exists(), "a junction in there isn't followed");
}

#[test]
fn a_damaged_package_changes_nothing() {
    let pc = Pc::new("bad package");
    pc.install(V1);
    let good = pc.make(V2, |_| {});
    let mut bytes = std::fs::read(&good.path).unwrap();
    let last = bytes.len() - 5;
    bytes[last] ^= 1;
    let path = pc.folder.join("bad.vly");
    std::fs::write(&path, bytes).unwrap();
    let before = pc.everything();
    let bad = pc.vlyget.open(&path).unwrap(); // only its files are wrong
    assert_eq!(kind(pc.vlyget.install(&bad, PLAIN, &mut Silent)), Kind::Untrusted);
    assert_same(pc.everything(), &before, "it should have changed nothing");
}

#[test]
fn a_record_that_cant_be_read_stops_everything() {
    let pc = Pc::new("record");
    pc.install(V1);
    let record = pc.vlyget.places.record();
    for text in ["", "{", "{\"schema\":2,\"apps\":{}}"] {
        std::fs::write(&record, text).unwrap();
        let error = pc.vlyget.install(&pc.make(V2, |_| {}), PLAIN, &mut Silent).unwrap_err();
        assert!(error.what.contains("installed.json"), "{error}");
        assert_eq!(std::fs::read_to_string(&record).unwrap(), text);
    }
}

#[test]
fn many_at_once() {
    let pc = Pc::new("at once");
    std::thread::scope(|scope| {
        for number in 0..6 {
            let pc = &pc;
            scope.spawn(move || {
                let package = pc.make(V1, |details| {
                    details["id"] = format!("app-{number}").into();
                    details["name"] = format!("App {number}").into();
                });
                pc.vlyget.install(&package, PLAIN, &mut Silent).unwrap();
            });
        }
    });
    assert_eq!(pc.vlyget.list().unwrap().len(), 6);
}

#[test]
fn what_was_there_before_vlyget_stays() {
    let pc = Pc::new("before");
    let places = &pc.vlyget.places;
    let theirs = places.version("app", V1);
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("mine.txt"), "mine").unwrap();
    let one = pc.make(V1, with_everything);
    pc.vlyget.install(&one, PLAIN, &mut Silent).unwrap_err();
    assert_eq!(std::fs::read(theirs.join("mine.txt")).unwrap(), b"mine");
    std::fs::remove_dir_all(&theirs).unwrap();

    let key = places.uninstall_key("app");
    registry::write(&format!("{key}\\More"), "a", &Value::number(1)).unwrap();
    assert_eq!(kind(pc.vlyget.install(&one, PLAIN, &mut Silent)), Kind::Conflict);
    assert!(registry::exists(&format!("{key}\\More")));
    registry::delete_key(&key).unwrap();

    // A command that something else replaced.
    pc.vlyget.install(&one, PLAIN, &mut Silent).unwrap();
    let command = places.commands().join("dummy.exe");
    let launch = command.with_extension("launch");
    let made = std::fs::read(&launch).unwrap();
    std::fs::write(&launch, places.current("app").join("other.exe").to_str().unwrap()).unwrap();
    assert_eq!(kind(pc.vlyget.install(&pc.make(V2, with_everything), PLAIN, &mut Silent)), Kind::Conflict);
    std::fs::write(&launch, made).unwrap();
    std::fs::write(&command, "mine").unwrap();
    assert_eq!(kind(pc.vlyget.install(&pc.make(V2, with_everything), PLAIN, &mut Silent)), Kind::Conflict);
    pc.vlyget.uninstall("app", false, PLAIN, &mut Silent).unwrap();
    assert_eq!(std::fs::read(&command).unwrap(), b"mine");
}

#[test]
fn settings_that_are_in_use_stop_a_purge() {
    use std::os::windows::fs::OpenOptionsExt;
    let pc = Pc::new("purge in use");
    let settings = pc.vlyget.places.roaming.join("Dummy");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("a.txt"), "").unwrap();
    pc.vlyget
        .install(&pc.make(V1, |details| details["dataFolders"] = json!(["%APPDATA%\\Dummy"])), PLAIN, &mut Silent)
        .unwrap();
    let before = pc.everything();
    let open = std::fs::File::options().read(true).share_mode(0).open(settings.join("a.txt")).unwrap();
    pc.vlyget.uninstall("app", true, PLAIN, &mut Silent).unwrap_err();
    assert_same(pc.everything(), &before, "it should have changed nothing");
    drop(open);
    stops_everywhere(&pc, |watch| pc.vlyget.uninstall("app", true, PLAIN, watch).map(|_| ()));
    assert!(!settings.exists());
}

#[test]
fn a_journal_that_cant_be_read_keeps_everything() {
    let pc = Pc::new("journal");
    pc.install(V1);
    let places = &pc.vlyget.places;
    let only_copy = places.work().join("x\\old-1");
    std::fs::create_dir_all(&only_copy).unwrap();
    let two = pc.make(V2, |_| {});
    let record = std::fs::read(places.record()).unwrap();
    for (journal, installed) in [("damaged", &record[..]), (r#"{"change":"x","undo":[]}"#, b"damaged")] {
        std::fs::write(places.journal(), journal).unwrap();
        std::fs::write(places.record(), installed).unwrap();
        pc.vlyget.install(&two, PLAIN, &mut Silent).unwrap_err();
        assert!(only_copy.exists() && places.journal().exists());
    }
}

/// VlyGet's own package also opens `.vly` files.
#[test]
fn the_type_of_vly_files() {
    let pc = Pc::new("file type");
    let places = &pc.vlyget.places;
    let own = |version: Version| {
        let mut details = details("vlyget", version);
        details["files"] = json!(["app.exe", "vlyget-window.exe"]);
        let bytes = package(&details, &[("app.exe", b"MZ"), ("vlyget-window.exe", b"MZ")]);
        let path = pc.folder.join(format!("vlyget {version}.vly"));
        std::fs::write(&path, bytes).unwrap();
        pc.vlyget.open(&path).unwrap()
    };
    let classes = places.classes_key("");
    let read = |key: &str, name: &str| {
        registry::read(&places.classes_key(key), name).unwrap().and_then(|value| value.as_text())
    };
    let install = |version| pc.vlyget.install(&own(version), PLAIN, &mut Silent).unwrap();
    let uninstall = |watch: &mut Watch| pc.vlyget.uninstall("vlyget", false, PLAIN, watch).unwrap();
    let window = places.current("vlyget").join("vlyget-window.exe").display().to_string();

    // `Classes` itself always exists on a real PC.
    registry::write(&places.classes_key("x"), "", &Value::text("")).unwrap();
    registry::delete_key(&places.classes_key("x")).unwrap();
    stops_everywhere(&pc, |watch| pc.vlyget.install(&own(V1), PLAIN, watch).map(|_| ()));
    assert_eq!(read(".vly", "").unwrap(), "VlyGet.Package");
    assert_eq!(read("VlyGet.Package", "").unwrap(), "VlyGet Package");
    assert_eq!(read("VlyGet.Package\\shell\\open\\command", "").unwrap(), format!("\"{window}\" \"%1\""));
    assert_eq!(read("VlyGet.Package\\DefaultIcon", "").unwrap(), format!("\"{window}\",-2"));
    install(V2);
    stops_everywhere(&pc, |watch| pc.vlyget.uninstall("vlyget", false, PLAIN, watch).map(|_| ()));
    let left = registry::subkeys(registry::Hive::User, classes.trim_end_matches('\\')).unwrap();
    assert!(left.is_empty(), "{left:?}");

    // Another program was there first. It stays the usual one, and is still there afterwards.
    registry::write(&places.classes_key(".vly"), "", &Value::text("Other.File")).unwrap();
    registry::write(&places.classes_key(".vly\\OpenWithProgids"), "Other.File", &Value::text("")).unwrap();
    install(V1);
    assert_eq!(read(".vly", "").unwrap(), "Other.File");
    assert!(read(".vly\\OpenWithProgids", "VlyGet.Package").is_some());
    uninstall(&mut Watch::default());
    assert!(read(".vly", "").unwrap() == "Other.File" && read(".vly\\OpenWithProgids", "Other.File").is_some());
    assert!(read(".vly\\OpenWithProgids", "VlyGet.Package").is_none() && read("VlyGet.Package", "").is_none());

    // Doctor puts back what's missing, and only that.
    let state = || {
        let found = pc.vlyget.examine();
        found.iter().find(|finding| finding.what.contains(".vly files")).map(|finding| finding.can_fix)
    };
    let others = places.classes_key(".vly\\OpenWithProgids");
    install(V1);
    assert_eq!(state(), Some(false), "it's the other program's");
    registry::delete_value(&others, "VlyGet.Package").unwrap();
    assert_eq!(state(), Some(true));
    pc.vlyget.fix(&mut Silent).unwrap();
    assert!(registry::read(&others, "VlyGet.Package").unwrap().is_some() && read(".vly", "").unwrap() == "Other.File");
    for odd in [Value::number(1), Value::text(""), Value::expanding("VlyGet.Package")] {
        registry::write(&places.classes_key(".vly"), "", &odd).unwrap();
        registry::delete_value(&others, "VlyGet.Package").unwrap();
        pc.vlyget.fix(&mut Silent).unwrap();
        assert_eq!(registry::read(&places.classes_key(".vly"), "").unwrap(), Some(odd));
    }
    registry::delete_value(&places.classes_key(".vly"), "").unwrap();
    assert_eq!(state(), Some(true));
    pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!((state(), read(".vly", "").unwrap().as_str()), (None, "VlyGet.Package"));
    uninstall(&mut Watch::default());

    // Changed by something else since.
    install(V1);
    let command = places.classes_key("VlyGet.Package\\shell\\open\\command");
    registry::write(&command, "", &Value::text("other.exe")).unwrap();
    registry::write(&places.classes_key(".vly\\OpenWithProgids"), "VlyGet.Package", &Value::text("theirs")).unwrap();
    let print = places.classes_key("VlyGet.Package\\shell\\print");
    registry::write(&print, "", &Value::text("theirs")).unwrap();
    registry::delete_value(&places.classes_key("VlyGet.Package\\DefaultIcon"), "").unwrap();
    pc.vlyget.fix(&mut Silent).unwrap();
    install(V2);
    assert_eq!(read("VlyGet.Package\\shell\\open\\command", "").unwrap(), "other.exe", "nothing takes it back");
    let mut watch = Watch::default();
    uninstall(&mut watch);
    assert_eq!(read("VlyGet.Package\\shell\\print", "").unwrap(), "theirs");
    assert_eq!(read(".vly\\OpenWithProgids", "VlyGet.Package").unwrap(), "theirs");
    assert!(read("VlyGet.Package\\DefaultIcon", "").is_none() && read("VlyGet.Package", "").is_none());
    assert!(watch.warnings.iter().any(|warning| warning.contains(".vly files")), "{:?}", watch.warnings);
    assert_eq!(read("VlyGet.Package\\shell\\open\\command", "").unwrap(), "other.exe");
}

fn abouts(found: &[vlyget_core::doctor::Finding]) -> Vec<(String, bool)> {
    // Without a catalog there's always a note.
    found.iter().filter(|f| f.about != "catalog").map(|f| (f.about.clone(), f.can_fix)).collect()
}

#[test]
fn doctor_repairs_what_is_safe() {
    let pc = Pc::new("doctor");
    let places = &pc.vlyget.places;
    let with_command = |details: &mut Json| details["setup"] = json!({ "commands": { "dummy": "app.exe" } });
    pc.vlyget.install(&pc.make(V1, with_command), PLAIN, &mut Silent).unwrap();
    pc.vlyget.install(&pc.make(V2, with_command), PLAIN, &mut Silent).unwrap();
    assert_eq!(abouts(&pc.vlyget.examine()), []);
    let good = pc.everything();

    // Each of these on its own, and then all of them.
    let key = places.uninstall_key("app");
    let break_it: [&dyn Fn(); 7] = [
        &|| junction::set(&pc.current(), &places.version("app", V1)).unwrap(),
        &|| junction::remove(&pc.current()).unwrap(),
        &|| std::fs::remove_file(places.programs.join("Dummy app.lnk")).unwrap(),
        &|| std::fs::remove_file(places.commands().join("dummy.exe")).unwrap(),
        &|| registry::delete_key(&key).unwrap(),
        &|| registry::write(&key, "DisplayVersion", &Value::text("1.0.0")).unwrap(),
        &|| registry::delete_value(&places.environment_key(), "Path").unwrap(),
    ];
    let same = |when: &str| {
        let without = |all: BTreeMap<String, String>| -> BTreeMap<String, String> {
            // A shortcut has the time in it, and the record the name of the last change.
            all.into_iter().filter(|(name, _)| !name.ends_with(".lnk") && !name.ends_with("installed.json")).collect()
        };
        assert_same(without(pc.everything()), &without(good.clone()), when);
        assert_eq!(shortcut::target(&places.programs.join("Dummy app.lnk")).unwrap(), pc.program());
    };
    for (index, break_it) in break_it.iter().enumerate() {
        break_it();
        let found = abouts(&pc.vlyget.examine());
        assert!(!found.is_empty() && found.iter().all(|(_, can_fix)| *can_fix), "{index}: {found:?}");
        let (fixed, left) = pc.vlyget.fix(&mut Silent).unwrap();
        assert!(!abouts(&fixed).is_empty() && abouts(&left).is_empty(), "{index}: {left:?}");
        same(&format!("number {index}"));
    }
    for index in [1, 2, 3, 4, 6] {
        break_it[index]();
    }
    let (_, left) = pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!(abouts(&left), []);
    same("all of them");
}

#[test]
fn doctor_leaves_the_rest_alone() {
    let pc = Pc::new("doctor careful");
    let places = &pc.vlyget.places;
    pc.install(V1);
    let link = places.programs.join("Dummy app.lnk");
    let theirs = pc.folder.join("theirs.exe");
    shortcut::write(&link, &theirs, "").unwrap();
    std::fs::write(pc.current().join("data/version.txt"), "damaged").unwrap();
    std::fs::create_dir(places.version("app", V3)).unwrap();
    let found = pc.vlyget.examine();
    assert_eq!(abouts(&found), [("app".into(), false), ("app".into(), false), ("app".into(), false)], "{found:?}");
    pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!(shortcut::target(&link).unwrap(), theirs);
    assert!(places.version("app", V3).exists());

    // A link to somewhere else.
    let elsewhere = pc.folder.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    junction::set(&pc.current(), &elsewhere).unwrap();
    registry::delete_key(&places.uninstall_key("app")).unwrap();
    pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!(junction::target(&pc.current()).unwrap(), elsewhere);
    assert!(registry::exists(&places.uninstall_key("app")), "that's repaired anyway");
}

#[test]
fn doctor_repairs_the_rest_around_a_replaced_command() {
    let pc = Pc::new("doctor command");
    let places = &pc.vlyget.places;
    let commands = json!({ "commands": { "one": "app.exe", "two": "app.exe" } });
    pc.vlyget.install(&pc.make(V1, |details| details["setup"] = commands), PLAIN, &mut Silent).unwrap();
    let (one, two) = (places.commands().join("one.exe"), places.commands().join("two.exe"));
    std::fs::write(&one, "theirs").unwrap();
    std::fs::remove_file(one.with_extension("launch")).unwrap();
    std::fs::remove_file(&two).unwrap();
    std::fs::remove_file(places.programs.join("Dummy app.lnk")).unwrap();
    registry::delete_value(&places.environment_key(), "Path").unwrap();
    let (_, left) = pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!(abouts(&left), [("app".into(), false)], "{left:?}");
    assert_eq!(std::fs::read(&one).unwrap(), b"theirs");
    assert!(two.exists() && places.programs.join("Dummy app.lnk").exists());
    // As the advice says.
    std::fs::remove_file(&one).unwrap();
    pc.vlyget.fix(&mut Silent).unwrap();
    assert!(one.exists() && abouts(&pc.vlyget.examine()).is_empty());
}

#[test]
fn doctor_brings_back_the_record() {
    let pc = Pc::new("doctor record");
    let with_command = |details: &mut Json| details["setup"] = json!({ "commands": { "dummy": "app.exe" } });
    pc.vlyget.install(&pc.make(V1, with_command), PLAIN, &mut Silent).unwrap();
    pc.vlyget.install(&pc.make(V2, with_command), PLAIN, &mut Silent).unwrap();
    let record = pc.vlyget.places.record();
    for text in [Some("damaged"), None] {
        match text {
            Some(text) => std::fs::write(&record, text).unwrap(),
            None => std::fs::remove_file(&record).unwrap(),
        }
        registry::delete_value(&pc.vlyget.places.environment_key(), "Path").unwrap();
        assert!(abouts(&pc.vlyget.examine()).contains(&("record".into(), true)));
        pc.vlyget.fix(&mut Silent).unwrap();
        assert_eq!(pc.vlyget.status("app").unwrap().version(), Some(V2));
        assert_eq!(abouts(&pc.vlyget.examine()), [], "once is enough, also for the PATH");
        pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
        pc.vlyget.rollback("app", PLAIN, &mut Silent).unwrap();
    }
    // A copy that doesn't have everything would lose an app.
    let lost = places_app(&pc, "other");
    std::fs::write(&record, "damaged").unwrap();
    assert!(abouts(&pc.vlyget.examine()).contains(&("record".into(), false)));
    pc.vlyget.fix(&mut Silent).ok();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "damaged");
    std::fs::remove_dir_all(lost).unwrap();
    pc.vlyget.fix(&mut Silent).unwrap();
    assert_eq!(pc.vlyget.status("app").unwrap().version(), Some(V2));

    // One from a newer VlyGet isn't damaged.
    std::fs::write(&record, r#"{"schema":9,"apps":{}}"#).unwrap();
    pc.vlyget.fix(&mut Silent).unwrap_err();
    assert!(std::fs::read_to_string(&record).unwrap().contains('9'));
}

/// A folder as another app would have it.
fn places_app(pc: &Pc, id: &str) -> PathBuf {
    let folder = pc.vlyget.places.app(id);
    std::fs::create_dir_all(folder.join("1.0.0")).unwrap();
    folder
}
