//! The tool as the developer uses it, except that the passphrase comes from a variable.

use std::path::Path;
use std::process::{Command, Output};
use vlyget_core::testkit::{self, CATALOG_KEY, Folder, PACKAGE_KEY, Server, details, dummy_app, package};
use vlyget_core::trust::Trust;
use vlyget_core::{Kind, Package, Silent, Version, VlyGet};

const PASSPHRASE: &str = "correct horse battery";

fn publish(folder: &Path, passphrase: &str, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vlyget-publish"));
    command
        .current_dir(folder)
        .env("VLYGET_TEST_PASSPHRASE", passphrase)
        .env("VLYGET_TEST_ANSWER", "yes")
        .args(arguments)
        .output()
        .unwrap()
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
fn a_build_can_sign_packages_but_not_the_catalog() {
    let folder = Folder::new("build");
    app(&folder, "1.2.3");
    for kind in ["package", "catalog"] {
        good(&folder, &["keygen", "--kind", kind, "--out", kind]);
    }
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vlyget-publish"));
        command.current_dir(&*folder).env_remove("VLYGET_TEST_PASSPHRASE").env("VLYGET_TEST_ANSWER", "yes");
        command.env("VLYGET_PASSPHRASE", PASSPHRASE).stdin(std::process::Stdio::null()).args(arguments);
        command.output().unwrap()
    };
    let output = run(&["pack", "the app ü", "--key", "package.vlykey"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let output = run(&["sign-catalog", "--key", "catalog.vlykey", "--serial", "1"]);
    assert_eq!(output.status.code(), Some(Kind::NeedsAnswer.exit_code()), "{}", text(&output.stderr));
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

/// A test key as a key file, made without this program.
fn write_key(folder: &Path, purpose: &str, private: &[u8; 32]) {
    use ed25519_dalek::pkcs8::EncodePrivateKey;
    let pem = ed25519_dalek::SigningKey::from_bytes(private).to_pkcs8_encrypted_pem(PASSPHRASE, Default::default());
    let public = vlyget_core::envelope::hex(&testkit::public(private));
    let key = serde_json::json!({
        "about": "TEST", "purpose": purpose, "owner": "TEST", "public": public, "private": pem.unwrap().as_str(),
    });
    std::fs::write(folder.join(format!("{purpose}.vlykey")), key.to_string()).unwrap();
}

#[test]
fn from_packages_to_a_website() {
    let (folder, server) = (Folder::new("catalog"), Server::start());
    write_key(&folder, "catalog", &CATALOG_KEY);
    let publish = |id: &str, version: Version| {
        let mut details = details(id, version);
        details["look"] = serde_json::json!({ "accent": "#8450a0" });
        details["description"] = "Shows <b>& more".into();
        server.put(&format!("{id}-{version}.vly"), package(&details, &[("app.exe", b"MZ")]))
    };
    let (one, two) = (publish("app", Version(1, 0, 0)), publish("app", Version(1, 1, 0)));
    let sign = ["sign-catalog", "--key", "catalog.vlykey"];
    let (exe, other) = (server.put("app.exe", b"MZ".to_vec()), server.put("other.exe", b"M2".to_vec()));
    let error = bad(&folder, &["add", &two, "--exe", &other], Kind::Conflict);
    assert!(error.contains("isn't the same program"), "{error}");
    good(&folder, &["add", &two, "--exe", &exe, "--keywords", "toy, small", "--released", "2027-01-02"]);
    let error = bad(&folder, &sign, Kind::Usage);
    assert!(error.contains("--serial 1"), "{error}");
    let said = good(&folder, &[&sign[..], &["--serial", "1"]].concat());
    assert!(said.contains("+ app is a new app") && said.contains(&two), "{said}");

    // An older one that comes later doesn't become the newest.
    good(&folder, &["add", &one, "--exe", &exe]);
    bad(&folder, &["add", &one], Kind::Conflict);
    server.put("app-1.0.0.vly", package(&details("app", Version(1, 0, 0)), &[("app.exe", b"MZ changed")]));
    let error = bad(&folder, &["add", &one], Kind::Conflict);
    assert!(error.contains("other contents"), "{error}");
    server.put("bad.vly", b"not a package".to_vec());
    bad(&folder, &["add", &format!("{}bad.vly", server.url)], Kind::Untrusted);
    bad(&folder, &["add", &format!("{}missing.vly", server.url)], Kind::Network);
    bad(&folder, &["add", "http://example.com/a.vly"], Kind::Network);

    good(&folder, &["withdraw", "app", "1.1.0", "--reason", "It's <broken>"]);
    bad(&folder, &["withdraw", "app", "9.0.0", "--reason", "x"], Kind::NotFound);
    let said = good(&folder, &sign);
    for line in [
        "number 2",
        "+ app 1.0.0 is a new version",
        "! app 1.1.0: withdrawn was \"\", now \"It's <broken>\"",
        "was \"1.1.0\", now \"1.0.0\"",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
    assert!(good(&folder, &sign).contains("None. It's only good for longer."));
    bad(&folder, &[&sign[..], &["--serial", "3"]].concat(), Kind::Usage);
    let output = Command::new(env!("CARGO_BIN_EXE_vlyget-publish")).current_dir(&*folder).args(sign).output().unwrap();
    assert_eq!(output.status.code(), Some(Kind::NeedsAnswer.exit_code()), "nobody agreed");
    let said = good(&folder, &["verify", "catalog/catalog.vlycat"]);
    assert!(said.contains("Number  3") && said.contains("app 1.0.0 (2 versions)"), "{said}");

    good(&folder, &["site", "--out", "site ü"]);
    good(&folder, &["site", "--out", "site ü"]);
    let read = |name: &str| std::fs::read_to_string(folder.join("site ü").join(name)).unwrap();
    let page = read("apps/app.html");
    let expected = [
        "vlyget install app<",
        "Shows &lt;b&gt;&amp; more",
        "It&#39;s &lt;broken&gt;",
        "Writes a small file",
        &one,
        &exe,
    ];
    for text in expected {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(page.contains("install.ps1))) app<"), "for someone without VlyGet: {page}");
    assert!(!page.contains("<script") && !page.contains(&format!("href=\"{two}")), "a withdrawn one has no link");
    assert!(read("index.html").contains("apps/app.html"));
    std::fs::create_dir(folder.join("mine")).unwrap();
    std::fs::write(folder.join("mine/index.html"), "mine").unwrap();
    bad(&folder, &["site", "--out", "mine"], Kind::Conflict);
}

/// Everything, from an app's folder to another PC and gone again.
#[test]
fn from_start_to_finish() {
    let (folder, server) = (Folder::new("whole chain Ünï 日本"), Server::start());
    write_key(&folder, "catalog", &CATALOG_KEY);
    write_key(&folder, "package", &PACKAGE_KEY);
    let mut places = folder.places();
    testkit::prepare(&places);
    places.catalog_url = format!("{}catalog.vlycat", server.url);
    let vlyget = VlyGet::new(places);

    let release = |version: Version| {
        app(&folder, &version.to_string());
        std::fs::write(folder.join("the app ü/app.exe"), dummy_app(version)).unwrap();
        good(&folder, &["pack", "the app ü", "--key", "package.vlykey"]);
        let name = format!("app-{version}.vly");
        let url = server.put(&name, std::fs::read(folder.join(&name)).unwrap());
        good(&folder, &["add", &url]);
        let serial = version.0.to_string();
        good(&folder, &["sign-catalog", "--key", "catalog.vlykey", "--serial", &serial]);
        server.put("catalog.vlycat", std::fs::read(folder.join("catalog/catalog.vlycat")).unwrap());
    };
    let install_newest = || {
        let catalog = vlyget.refresh(&mut Silent).unwrap().catalog;
        let found = catalog.search("dummy")[0];
        let newest = found.release(found.latest.unwrap()).unwrap();
        let download = vlyget.download(found, newest, &mut Silent).unwrap();
        vlyget.install(&download.package, Default::default(), &mut Silent).unwrap()
    };
    let active = || vlyget_core::package::hash_file(&vlyget.places.current("app").join("app.exe")).unwrap();
    let hash = |version| vlyget_core::package::hash(&dummy_app(version)[..]).unwrap();
    let (one, two) = (Version(1, 0, 0), Version(2, 0, 0));
    release(one);
    assert_eq!(install_newest().version, one);
    release(two);
    assert_eq!(install_newest().from, Some(one));
    assert_eq!(active(), hash(two));
    vlyget.rollback("app", Default::default(), &mut Silent).unwrap();
    assert_eq!(active(), hash(one));
    vlyget.uninstall("app", false, Default::default(), &mut Silent).unwrap();
    assert!(vlyget.list().unwrap().is_empty() && !vlyget.places.app("app").exists());
}
