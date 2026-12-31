//! The tool as the developer uses it, except that the passphrase comes from a variable.

use std::path::Path;
use std::process::{Command, Output};
use vlyget_core::testkit::{Folder, dummy_app};
use vlyget_core::trust::Trust;
use vlyget_core::{Kind, Package, Version};

const PASSPHRASE: &str = "correct horse battery";

fn publish(folder: &Path, passphrase: &str, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vlyget-publish"));
    command.current_dir(folder).env("VLYGET_TEST_PASSPHRASE", passphrase).args(arguments).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.into()).unwrap()
}

/// Runs it and gives back what it said.
fn good(folder: &Path, arguments: &[&str]) -> String {
    let output = publish(folder, PASSPHRASE, arguments);
    assert!(output.status.success(), "{arguments:?}: {}", text(&output.stderr));
    text(&output.stdout) + &text(&output.stderr)
}

fn bad(folder: &Path, arguments: &[&str], kind: Kind) -> String {
    let output = publish(folder, PASSPHRASE, arguments);
    let error = text(&output.stderr);
    assert_eq!(output.status.code(), Some(kind.exit_code()), "{arguments:?}: {error}");
    error
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\x01\0";

fn app(folder: &Folder, version: &str) -> serde_json::Value {
    let app = folder.join("the app ü");
    std::fs::create_dir_all(app.join("lib/deep")).unwrap();
    std::fs::create_dir_all(app.join("assets")).unwrap();
    std::fs::write(app.join("app.exe"), dummy_app(Version(1, 2, 3))).unwrap();
    std::fs::write(app.join("lib/b.txt"), "b").unwrap();
    std::fs::write(app.join("lib/deep/a 日本.txt"), "a").unwrap();
    std::fs::write(app.join("assets/icon.png"), PNG).unwrap();
    let mut details = vlyget_core::testkit::details("app", version.parse().unwrap());
    details["files"] = serde_json::json!(["app.exe", "lib/"]);
    details["look"] = serde_json::json!({ "icon": "assets/icon.png", "accent": "#8450a0", "banner": null });
    std::fs::write(app.join("vlyget.json"), details.to_string()).unwrap();
    details
}

#[test]
fn from_a_key_to_a_package() {
    let folder = Folder::new("publish");
    app(&folder, "1.0.0");
    let said = good(&folder, &["keygen", "--kind", "package", "--out", "mine", "--owner", "someone"]);
    let line = said.lines().find(|line| line.starts_with("package ")).unwrap();
    let file = std::fs::read_to_string(folder.join("mine.vlykey")).unwrap();
    assert!(file.contains("BEGIN ENCRYPTED PRIVATE KEY") && !said.contains("PRIVATE KEY-"));

    let pack = ["pack", "the app ü", "--key", "mine.vlykey", "--version", "1.2.3"];
    let said = good(&folder, &pack);
    assert!(said.contains("Created app-1.2.3.vly") && said.contains("doesn't trust the key"), "{said}");
    bad(&folder, &pack, Kind::Conflict);
    bad(&folder, &["verify", "app-1.2.3.vly"], Kind::Untrusted);

    // As VlyGet would see it with this key.
    let trust = Trust::read(line).unwrap();
    let package = Package::open(&folder.join("app-1.2.3.vly"), &trust).unwrap();
    package.check().unwrap();
    assert_eq!((package.header.version, package.signed_by.as_str()), (Version(1, 2, 3), "someone"));
    let paths: Vec<_> = package.header.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, [".vlyget/icon.png", "app.exe", "lib/b.txt", "lib/deep/a 日本.txt"]);
    assert_eq!(package.read_file(".vlyget/icon.png").unwrap(), PNG);
}

#[test]
fn keys_are_careful() {
    let folder = Folder::new("keys");
    app(&folder, "1.2.3");
    good(&folder, &["keygen", "--kind", "catalog", "--out", "catalog.vlykey"]);
    bad(&folder, &["keygen", "--kind", "catalog", "--out", "catalog.vlykey"], Kind::Conflict);
    bad(&folder, &["keygen", "--kind", "other", "--out", "x"], Kind::Usage);
    let error = bad(&folder, &["pack", "the app ü", "--key", "catalog.vlykey"], Kind::Usage);
    assert!(error.contains("catalog key"), "{error}");
    good(&folder, &["keygen", "--kind", "package", "--out", "package"]);
    let output = publish(&folder, "another passphrase", &["pack", "the app ü", "--key", "package.vlykey"]);
    assert!(output.status.code() == Some(1) && text(&output.stderr).contains("passphrase is wrong"));
    assert!(!folder.join("app-1.2.3.vly").exists());
    let output = publish(&folder, "short", &["keygen", "--kind", "package", "--out", "short"]);
    assert!(output.status.code() == Some(2) && !folder.join("short.vlykey").exists());

    std::fs::create_dir_all(folder.join("repo/.git")).unwrap();
    let error = bad(&folder, &["keygen", "--kind", "package", "--out", "repo/key"], Kind::Usage);
    assert!(error.contains("Git repository"), "{error}");
}

#[test]
fn mistakes_in_the_app() {
    let folder = Folder::new("mistakes");
    let details = app(&folder, "1.2.3");
    good(&folder, &["keygen", "--kind", "package", "--out", "key"]);
    let check = |change: &dyn Fn(&mut serde_json::Value), kind, expected: &str| {
        let mut details = details.clone();
        change(&mut details);
        std::fs::write(folder.join("the app ü/vlyget.json"), details.to_string()).unwrap();
        let error = bad(&folder, &["pack", "the app ü", "--key", "key.vlykey"], kind);
        assert!(error.contains(expected), "{expected}: {error}");
    };
    check(&|details| details["files"] = serde_json::json!(["other.exe"]), Kind::NotFound, "other.exe");
    check(&|details| details["files"] = serde_json::json!(["lib/"]), Kind::Untrusted, "app.exe isn't one of its files");
    check(&|details| details["files"] = serde_json::json!(["../key.vlykey"]), Kind::Usage, "safe path");
    check(&|details| details["look"]["icon"] = "app.exe".into(), Kind::Usage, "PNG");
    check(&|details| details["setup"] = serde_json::json!({ "links": {} }), Kind::Usage, "not supported yet");
    check(
        &|details| {
            details["updates"] = "self".into();
            details["version"] = "2.0.0".into();
        },
        Kind::Usage,
        "says that it's version 1.2.3",
    );
    bad(&folder, &["pack", "missing", "--key", "key.vlykey"], Kind::NotFound);
    bad(&folder, &["nonsense"], Kind::Usage);
}
