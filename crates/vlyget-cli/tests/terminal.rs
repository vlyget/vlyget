//! `vlyget` as someone uses it in a terminal, or a script does.

use serde_json::{Value as Json, json};
use std::path::PathBuf;
use std::process::{Command, Output};
use vlyget_core::testkit::{self, Folder, details, dummy_app, package};
use vlyget_core::windows::junction;
use vlyget_core::{Kind, Places, Silent, Version, VlyGet};

struct Pc {
    folder: Folder,
    places: Places,
}

impl Pc {
    fn new(name: &str) -> Self {
        let folder = Folder::new(&format!("{name} Ünï 日本"));
        let places = folder.places();
        testkit::prepare(&places);
        Self { folder, places }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vlyget"));
        command.current_dir(&*self.folder).env("VLYGET_TEST_HOME", &*self.folder);
        command.env("VLYGET_TEST_REGISTRY", self.folder.registry()).args(arguments);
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
    assert!(look["action"] == "install" && look["dryRun"] == true, "{look}");
    assert!(!pc.places.record().exists());
    pc.json(&["install", "one ü.vly", "--yes"], 0);
    assert_eq!(pc.json(&["install", "two.vly", "--yes"], 0)["from"], "1.0.0");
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
