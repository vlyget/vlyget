//! `vlyget` as someone uses it in a terminal, or a script does.

use serde_json::{Value as Json, json};
use std::path::PathBuf;
use std::process::{Command, Output};
use vlyget_core::testkit::{self, CATALOG_KEY, Folder, Server, details, dummy_app, package};
use vlyget_core::windows::junction;
use vlyget_core::{Kind, Places, Silent, Version, VlyGet};

struct Pc {
    folder: Folder,
    places: Places,
    server: Server,
}

impl Pc {
    fn new(name: &str) -> Self {
        let folder = Folder::new(&format!("{name} Ünï 日本"));
        let places = folder.places();
        testkit::prepare(&places);
        Self { folder, places, server: Server::start() }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vlyget"));
        command.current_dir(&*self.folder).env("VLYGET_TEST_HOME", &*self.folder);
        command.env("VLYGET_TEST_REGISTRY", self.folder.registry()).args(arguments);
        command.env("VLYGET_TEST_CATALOG", format!("{}catalog.vlycat", self.server.url));
        command
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    /// With `--json`, which has to be all there is on stdout.
    fn json(&self, arguments: &[&str], code: i32) -> Json {
        let output = self.run(&[arguments, &["--json"]].concat());
        let (said, problem) = (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap());
        assert_eq!(output.status.code(), Some(code), "{arguments:?}: {said}{problem}");
        let json: Json = serde_json::from_str(&said).unwrap_or_else(|error| panic!("{error}: {said}"));
        assert!(problem.is_empty() && json["ok"] == (code == 0), "{said}{problem}");
        json
    }

    /// Makes `name`, a package of this version.
    fn make(&self, name: &str, version: Version, change: impl FnOnce(&mut Json)) -> PathBuf {
        let mut details = details("app", version);
        details["setup"] = json!({ "commands": { "dummy": "app.exe" } });
        change(&mut details);
        let path = self.folder.join(name);
        std::fs::write(&path, package(&details, &[("app.exe", &dummy_app(version))])).unwrap();
        path
    }
}

#[test]
fn from_start_to_finish() {
    let pc = Pc::new("start to finish");
    pc.make("one ü.vly", Version(1, 0, 0), |_| {});
    pc.make("two.vly", Version(2, 0, 0), |_| {});
    assert_eq!(pc.json(&["list"], 0)["apps"], json!([]));
    let look = pc.json(&["install", "one ü.vly", "--dry-run"], 0);
    assert!(look["results"][0]["action"] == "install" && look["dryRun"] == true, "{look}");
    assert!(!pc.places.record().exists());
    pc.json(&["install", "one ü.vly", "--yes"], 0);
    assert_eq!(pc.json(&["install", "two.vly", "--yes"], 0)["results"][0]["from"], "1.0.0");
    let list = pc.json(&["list"], 0);
    assert!(list["apps"][0]["version"] == "2.0.0" && list["apps"][0]["previous"] == "1.0.0", "{list}");
    assert_eq!(pc.json(&["info", "app"], 0)["details"]["license"], "MIT");

    // Its terminal command, which gets exactly what was typed.
    use std::os::windows::process::CommandExt;
    let launcher = pc.folder.join("dummy ü.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_vlyget-launcher"), &launcher).unwrap();
    std::fs::copy(pc.places.commands().join("dummy.launch"), launcher.with_extension("launch")).unwrap();
    let raw = r#"--say "a b" "c\\" d"e"f *"#;
    let output = Command::new(&launcher).raw_arg(raw).output().unwrap();
    assert!(output.status.success(), "it has a window, so the terminal doesn't wait");
    std::fs::write(launcher.with_extension("launch"), "C:\\Windows\\System32\\cmd.exe").unwrap();
    let output = Command::new(&launcher).raw_arg(r#"/c echo "a  b" %OS%& exit 7"#).output().unwrap();
    assert_eq!(
        (output.status.code(), String::from_utf8(output.stdout).unwrap().trim()),
        (Some(7), "\"a  b\" Windows_NT")
    );

    assert_eq!(pc.json(&["rollback", "app", "--yes"], 0)["version"], "1.0.0");
    let removed = pc.run(&["uninstall", "app", "--yes", "--quiet"]);
    assert!(removed.status.success() && removed.stdout.is_empty() && removed.stderr.is_empty());
    assert_eq!(pc.json(&["uninstall", "app", "--yes"], Kind::NotFound.exit_code())["error"]["code"], "not-found");
}

#[test]
fn it_never_waits_for_an_answer_that_cant_come() {
    let pc = Pc::new("no terminal");
    pc.make("a.vly", Version(1, 0, 0), |_| {});
    let error = pc.json(&["install", "a.vly"], Kind::NeedsAnswer.exit_code());
    assert_eq!(error["error"]["code"], "needs-answer");
    let output = pc.run(&["install", "a.vly"]);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.code() == Some(5) && said.contains("Nothing was changed.") && said.contains("--yes"),
        "{said}"
    );
    pc.json(&["install", "a.vly", "-y"], 0);
    pc.make("older.vly", Version(0, 9, 0), |_| {});
    let error = pc.json(&["install", "older.vly", "-y"], Kind::Conflict.exit_code());
    assert!(error["error"]["next"].as_str().unwrap().contains("--allow-older"), "{error}");
    pc.json(&["install", "older.vly", "-y", "--allow-older"], 0);
    assert_eq!(pc.json(&["install"], Kind::Usage.exit_code())["error"]["code"], "usage");
}

#[test]
fn files_that_arent_trusted() {
    let pc = Pc::new("untrusted");
    let path = pc.make("a.vly", Version(1, 0, 0), |_| {});
    let good = std::fs::read(&path).unwrap();
    let seen = pc.json(&["inspect", "a.vly"], 0);
    assert!(seen["trusted"] == true && seen["signedBy"] == "TEST" && seen["details"]["name"] == "Dummy app");
    pc.json(&["unpack", "a.vly", "out ü"], 0);
    assert!(pc.folder.join("out ü/app.exe").exists() && !pc.places.record().exists());
    pc.json(&["unpack", "a.vly", "out ü"], Kind::Conflict.exit_code());

    // An empty folder that was there stays, also if the package is damaged.
    std::fs::create_dir(pc.folder.join("empty")).unwrap();
    let mut damaged_file = good.clone();
    *damaged_file.last_mut().unwrap() ^= 1;
    let mut damaged_header = good.clone();
    damaged_header[40] ^= 1;
    let (header, files) = testkit::header(&details("app", Version(1, 0, 0)), &[("app.exe", b"x")]);
    let unknown_key = testkit::seal(&serde_json::to_vec(&header).unwrap(), &files, &[9; 32]);
    for bytes in [damaged_file, damaged_header, unknown_key, b"MZ".to_vec()] {
        std::fs::write(&path, bytes).unwrap();
        let output = pc.run(&["inspect", "a.vly"]);
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.code() == Some(4) && said.contains("NOT TRUSTED") && !said.contains("Dummy"), "{said}");
        assert!(output.stdout.is_empty());
        for command in [
            &["inspect", "a.vly"][..],
            &["unpack", "a.vly", "other"],
            &["unpack", "a.vly", "empty"],
            &["install", "a.vly", "-y"],
        ] {
            assert_eq!(pc.json(command, 4)["error"]["code"], "untrusted");
        }
        assert!(pc.folder.join("empty").exists());
        assert!(!pc.folder.join("other").exists() && pc.json(&["list"], 0)["apps"] == json!([]));
    }
}

#[test]
fn two_at_once() {
    let pc = Pc::new("two");
    for name in ["a", "b", "c", "d"] {
        pc.make(&format!("{name}.vly"), Version(1, 0, 0), |details| {
            details["id"] = name.into();
            details["name"] = name.into();
            details["setup"] = json!({ "commands": { name: "app.exe" } });
        });
    }
    let start = |name: &str| pc.command(&["install", &format!("{name}.vly"), "-y", "-q"]).spawn().unwrap();
    for mut child in ["a", "b", "c", "d"].map(start) {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(pc.json(&["list"], 0)["apps"].as_array().unwrap().len(), 4);
}

/// Ends VlyGet at every step of an update, as if the power went out.
#[test]
fn stopped_in_the_middle() {
    stopped_everywhere(false);
}

/// The same for a repair, where the new folder has the name of the old one.
#[test]
fn stopped_in_the_middle_of_a_repair() {
    stopped_everywhere(true);
}

fn stopped_everywhere(repairs: bool) {
    let one_by_one = std::sync::atomic::AtomicU32::new(1);
    let last = std::sync::atomic::AtomicU32::new(u32::MAX);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                loop {
                    let step = one_by_one.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if step > last.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    if !stop_at(step, repairs) {
                        last.fetch_min(step, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
    });
    assert!(last.into_inner() > 20, "there should be more steps than that");
}

/// False if there's no such step.
fn stop_at(step: u32, repairs: bool) -> bool {
    let pc = Pc::new(&format!("stop {repairs} {step}"));
    let vlyget = VlyGet::new(pc.places.clone());
    for version in [Version(1, 0, 0), Version(2, 0, 0)] {
        let path = pc.make("a.vly", version, |_| {});
        vlyget.install(&vlyget.open(&path).unwrap(), Default::default(), &mut Silent).unwrap();
    }
    if !repairs {
        pc.make("a.vly", Version(3, 0, 0), |_| {});
    }
    let output = pc
        .command(&["install", "a.vly", "-y", "--repair"])
        .env("VLYGET_TEST_CRASH", step.to_string())
        .output()
        .unwrap();
    if output.status.success() {
        return false;
    }
    assert_eq!(output.status.code(), Some(99), "{}", String::from_utf8_lossy(&output.stderr));

    // Even before anything is put right, there's a complete app.
    let current = junction::target(&pc.places.current("app")).unwrap();
    let program = std::fs::read(current.join("app.exe")).unwrap();
    assert!([Version(2, 0, 0), Version(3, 0, 0)].iter().any(|version| dummy_app(*version) == program), "step {step}");
    pc.json(&["list"], 0);

    // The next change first undoes that one, or notices that it was complete.
    let was_complete = !repairs && pc.json(&["list"], 0)["apps"][0]["version"] == "3.0.0";
    let done = pc.json(&["rollback", "app", "-y"], 0);
    assert_eq!(done["version"], if was_complete { "2.0.0" } else { "1.0.0" }, "step {step}: {done}");
    assert!(!pc.places.journal().exists() && !pc.places.work().exists(), "step {step}");
    true
}

/// Puts these versions of these apps on the server, and a catalog with them.
fn publish(pc: &Pc, serial: u64, apps: &[(&str, &[Version], Option<Version>)]) {
    let listed = apps.iter().map(|(id, versions, withdrawn)| {
        let files: Vec<(Version, String, Vec<u8>)> = versions
            .iter()
            .map(|version| {
                let mut details = details(id, *version);
                details["updates"] = "self".into();
                let bytes = package(&details, &[("app.exe", &dummy_app(*version))]);
                (*version, pc.server.put(&format!("{id}-{version}.vly"), bytes.clone()), bytes)
            })
            .collect();
        let reason = |version| (Some(version) == *withdrawn).then_some("It loses settings");
        let list: Vec<_> = files.iter().map(|(v, url, bytes)| (*v, url.as_str(), &bytes[..], reason(*v))).collect();
        testkit::listed(id, &list)
    });
    let catalog = testkit::catalog(serial, 30, listed.collect());
    pc.server.put("catalog.vlycat", testkit::sign_catalog(&catalog, &CATALOG_KEY));
}

#[test]
fn by_name() {
    const V1: Version = Version(1, 0, 0);
    const V2: Version = Version(2, 0, 0);
    let pc = Pc::new("by name");
    assert_eq!(pc.json(&["search"], Kind::Network.exit_code())["error"]["code"], "network");
    publish(&pc, 1, &[("one", &[V1], None), ("two", &[V1], None)]);
    assert_eq!(pc.json(&["search", "TOY", "one"], 0)["apps"][0]["latest"], "1.0.0");
    assert_eq!(pc.json(&["info", "one"], 0)["listed"]["id"], "one");

    // One that doesn't exist, or can't, doesn't stop the others.
    let done = pc.json(&["install", "Not_A_Name", "one@x", "one", "-y", "--dry-run"], Kind::Usage.exit_code());
    assert_eq!(done["results"][2]["ok"], true, "{done}");
    let done = pc.json(&["install", "one", "nope", "two", "one", "-y"], Kind::NotFound.exit_code());
    let results = done["results"].as_array().unwrap();
    assert_eq!(results.iter().map(|r| r["ok"].as_bool().unwrap()).collect::<Vec<_>>(), [true, false, true]);
    assert!(results[1]["error"]["code"] == "not-found" && done["error"]["changed"].is_string(), "{done}");
    let said = String::from_utf8(pc.run(&["install", "one", "nope", "-y"]).stderr).unwrap();
    assert!(said.contains("nope: The catalog has no app") && said.contains("1 of 2 didn't work: nope."), "{said}");
    assert_eq!(pc.json(&["install", "one", "-y"], 0)["results"][0]["action"], "none");
    assert_eq!(pc.json(&["install", "nope", "nada", "-y"], 3)["error"]["code"], "not-found");

    publish(&pc, 2, &[("one", &[V1, V2], None), ("two", &[V1, V2], None)]);
    assert_eq!(pc.json(&["refresh"], 0)["serial"], 2);
    assert_eq!(pc.json(&["list"], 0)["apps"][0]["newer"], "2.0.0");
    assert_eq!(pc.json(&["pin", "two"], 0)["warnings"].as_array().unwrap().len(), 1, "it can update itself");
    let look = pc.json(&["update"], 0);
    assert!(look["updates"][0]["to"] == "2.0.0" && look["updates"][1]["pinned"] == true, "{look}");
    assert_eq!(pc.json(&["update", "two", "-y"], 0)["results"], json!([]));
    let done = pc.json(&["update", "--all", "-y"], 0);
    assert!(done["results"].as_array().unwrap().len() == 1 && done["results"][0]["from"] == "1.0.0", "{done}");
    pc.json(&["unpin", "two"], 0);
    pc.json(&["update", "--all", "-y"], 0);
    assert_eq!(pc.json(&["list"], 0)["apps"][1]["version"], "2.0.0");

    // A version that's withdrawn after it was installed.
    publish(&pc, 3, &[("one", &[V1, V2], Some(V2)), ("two", &[V1, V2], None)]);
    pc.json(&["refresh"], 0);
    let list = pc.json(&["list"], 0);
    assert_eq!(list["apps"][0]["withdrawn"], "It loses settings");
    assert!(list["warnings"][0].as_str().unwrap().contains("vlyget install one --allow-older"), "{list}");
    let error = pc.json(&["install", "one@2.0.0", "-y"], Kind::Withdrawn.exit_code());
    assert!(error["error"]["next"].as_str().unwrap().contains("1.0.0"), "{error}");
    assert_eq!(pc.json(&["update", "--all", "-y"], 0)["results"], json!([]), "it's never taken away by itself");
    assert_eq!(pc.json(&["update", "one", "-y"], Kind::Conflict.exit_code())["error"]["code"], "conflict");
    assert_eq!(pc.json(&["install", "one@2.0.0", "-y", "--repair"], 9)["error"]["code"], "withdrawn");
    pc.json(&["install", "one", "-y", "--allow-older"], 0);
    assert_eq!(pc.json(&["rollback", "one", "-y"], 9)["error"]["code"], "withdrawn");

    // Without the server, everything that's already here still works.
    pc.server.remove("catalog.vlycat");
    for command in [&["list"][..], &["info", "one"], &["rollback", "two", "-y"], &["uninstall", "two", "-y"]] {
        pc.json(command, 0);
    }
    pc.json(&["refresh"], 6);
}

#[test]
fn moving_to_another_pc() {
    const V1: Version = Version(1, 0, 0);
    const V2: Version = Version(2, 0, 0);
    let apps: &[(&str, &[Version], Option<Version>)] = &[("one", &[V1, V2], None), ("two", &[V1, V2], None)];
    let old = Pc::new("old");
    publish(&old, 1, apps);
    old.json(&["install", "one@1.0.0", "two@1.0.0", "-y"], 0);
    old.json(&["pin", "two"], 0);
    old.json(&["export", "apps ü.json"], 0);
    old.json(&["export", "apps ü.json"], Kind::Conflict.exit_code());
    old.json(&["export", "apps ü.json", "-y"], 0);

    let new = Pc::new("new");
    publish(&new, 1, apps);
    std::fs::copy(old.folder.join("apps ü.json"), new.folder.join("list.json")).unwrap();
    new.json(&["import", "list.json", "--dry-run"], 0);
    assert_eq!(new.json(&["list"], 0)["apps"], json!([]));
    new.json(&["import", "list.json", "-y"], 0);
    let list = new.json(&["list"], 0);
    let state = |index: usize| (list["apps"][index]["version"].clone(), list["apps"][index]["pinned"].clone());
    assert_eq!((state(0), state(1)), ((json!("2.0.0"), json!(false)), (json!("1.0.0"), json!(true))));
    assert_eq!(new.json(&["import", "list.json", "-y"], 0)["skipped"], json!(["one", "two"]));
    std::fs::write(new.folder.join("list.json"), "{}").unwrap();
    new.json(&["import", "list.json", "-y"], Kind::Usage.exit_code());
}

#[test]
fn an_expired_catalog_says_so_every_time() {
    let pc = Pc::new("expired");
    let (one, two) = (Version(1, 0, 0), Version(2, 0, 0));
    let path = pc.make("a.vly", one, |_| {});
    let bytes = std::fs::read(path).unwrap();
    let url = "https://example.com/a.vly";
    let app = testkit::listed("app", &[(one, url, &bytes, Some("It loses settings")), (two, url, &bytes, None)]);
    pc.json(&["install", "a.vly", "-y"], 0);
    pc.json(&["pin", "app"], 0);
    pc.server.put("catalog.vlycat", testkit::sign_catalog(&testkit::catalog(1, -1, vec![app]), &CATALOG_KEY));
    pc.json(&["refresh"], 0);
    for (command, code) in
        [(&["list"][..], 0), (&["info", "app"], 0), (&["inspect", "a.vly"], 0), (&["install", "a.vly", "-y"], 9)]
    {
        let warnings = pc.json(command, code)["warnings"].to_string();
        assert!(warnings.contains("The catalog expired"), "{command:?}: {warnings}");
    }
    // `update` would skip it, because it's pinned.
    assert!(pc.json(&["list"], 0)["warnings"].to_string().contains("vlyget install app"));
}

/// VlyGet's own package, with the real programs.
fn own_package(pc: &Pc, version: Version) -> Vec<u8> {
    let mut details = details("vlyget", version);
    details["name"] = "VlyGet".into();
    details["files"] = json!(["vlyget.exe", "vlyget-launcher.exe", "vlyget-window.exe"]);
    details["run"] = "vlyget.exe".into();
    details["shortcut"] = false.into();
    details["setup"] = json!({ "commands": { "vlyget": "vlyget.exe" } });
    let vlyget = std::fs::read(env!("CARGO_BIN_EXE_vlyget")).unwrap();
    let launcher = std::fs::read(env!("CARGO_BIN_EXE_vlyget-launcher")).unwrap();
    // Something that can run, to be there while VlyGet is changed.
    let window = dummy_app(Version(1, 0, 0));
    let files = [("vlyget.exe", &vlyget[..]), ("vlyget-launcher.exe", &launcher), ("vlyget-window.exe", &window)];
    let bytes = package(&details, &files);
    std::fs::write(pc.folder.join(format!("vlyget-{version}.vly")), &bytes).unwrap();
    bytes
}

/// Runs the one that's installed, as a terminal would.
fn installed(pc: &Pc, arguments: &[&str], code: i32) -> Json {
    let mut command = Command::new(pc.places.commands().join("vlyget.exe"));
    command.current_dir(&*pc.folder).env("VLYGET_TEST_HOME", &*pc.folder);
    command.env("VLYGET_TEST_REGISTRY", pc.folder.registry());
    command.env("VLYGET_TEST_CATALOG", format!("{}catalog.vlycat", pc.server.url));
    let output = command.args(arguments).arg("--json").output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(code), "{arguments:?}: {said}{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_str(&said).unwrap()
}

#[test]
fn vlyget_looks_after_itself() {
    let (one, two) = (Version(1, 0, 0), Version(2, 0, 0));
    let pc = Pc::new("itself");
    assert_eq!(pc.json(&["self-update"], Kind::NotFound.exit_code())["error"]["code"], "not-found");
    own_package(&pc, one);
    let bytes = own_package(&pc, two);
    // As the installer does it, twice.
    pc.json(&["install", "vlyget-1.0.0.vly", "--repair", "-y"], 0);
    pc.json(&["install", "vlyget-1.0.0.vly", "--repair", "-y"], 0);
    assert_eq!(installed(&pc, &["doctor"], 0)["findings"].as_array().unwrap().len(), 1, "only that there's no catalog");
    // Its window is open the whole time.
    let window = pc.places.version("vlyget", one).join("vlyget-window.exe");
    let mut window = Command::new(window).current_dir(std::env::temp_dir()).spawn().unwrap();

    let url = pc.server.put("vlyget-2.0.0.vly", bytes.clone());
    let app = testkit::listed("vlyget", &[(two, &url, &bytes, None)]);
    pc.server.put("catalog.vlycat", testkit::sign_catalog(&testkit::catalog(1, 30, vec![app]), &CATALOG_KEY));
    let version = |pc: &Pc| installed(pc, &["list"], 0)["apps"][0]["version"].as_str().unwrap().to_string();
    let done = installed(&pc, &["self-update", "-y"], 0);
    assert!(done["results"][0]["from"] == "1.0.0" && version(&pc) == "2.0.0", "{done}");
    assert_eq!(installed(&pc, &["self-update", "-y"], 0)["results"], json!([]));
    // It replaces itself while it runs, and goes back.
    installed(&pc, &["install", "vlyget", "--repair", "-y"], 0);
    installed(&pc, &["rollback", "vlyget", "-y"], 0);
    assert_eq!(version(&pc), "1.0.0");
    installed(&pc, &["install", "vlyget-1.0.0.vly", "--repair", "-y"], 0);
    assert!(window.try_wait().unwrap().is_none(), "nobody closed it");

    // Other apps shouldn't be left alone without a warning.
    pc.make("a.vly", one, |details| details["setup"] = json!({ "commands": { "dummy": "app.exe" } }));
    installed(&pc, &["install", "a.vly", "-y"], 0);
    let error = installed(&pc, &["uninstall", "vlyget", "-y"], Kind::Conflict.exit_code());
    assert!(error["error"]["what"].as_str().unwrap().contains("Dummy app"), "{error}");
    installed(&pc, &["uninstall", "vlyget", "-y", "--keep-apps"], 0);
    assert!(!pc.places.app("vlyget").exists() && !pc.places.commands().join("vlyget.exe").exists());
    assert!(pc.places.current("app").join("app.exe").exists() && pc.places.commands().join("dummy.exe").exists());
    // A VlyGet that's installed later still knows them.
    pc.json(&["install", "vlyget-1.0.0.vly", "--repair", "-y"], 0);
    installed(&pc, &["uninstall", "app", "-y"], 0);

    // With nothing else there, nothing is left.
    installed(&pc, &["uninstall", "vlyget", "-y"], 0);
    let left = |folder: &std::path::Path| -> Vec<_> {
        std::fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()).collect()
    };
    assert!(!pc.places.root.exists(), "{:?}", left(&pc.places.root));
    let path = vlyget_core::windows::registry::read(&pc.places.environment_key(), "Path").unwrap();
    assert_eq!(path.unwrap().as_text().unwrap(), "");
    window.kill().unwrap();
    window.wait().unwrap();
}

#[test]
fn doctor_exit_codes() {
    let pc = Pc::new("doctor");
    pc.make("a.vly", Version(1, 0, 0), |_| {});
    pc.json(&["install", "a.vly", "-y"], 0);
    pc.json(&["doctor"], 0);
    junction::remove(&pc.places.current("app")).unwrap();
    let found = pc.json(&["doctor"], Kind::Problems.exit_code());
    assert!(
        found["findings"].as_array().unwrap().iter().any(|f| f["about"] == "app" && f["canFix"] == true),
        "{found}"
    );
    let fixed = pc.json(&["doctor", "--fix"], 0);
    assert_eq!(fixed["fixed"][0]["about"], "app");
    pc.json(&["doctor"], 0);
}
