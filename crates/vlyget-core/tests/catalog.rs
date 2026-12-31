//! The catalog, releases on GitHub and downloads that aren't what they should be, and working without the internet.

use proptest::prelude::*;
use vlyget_core::catalog::{Advice, Catalog, Listed};
use vlyget_core::github::Release;
use vlyget_core::install::Options;
use vlyget_core::testkit::{self, Folder, Server, details, listed, package, repo};
use vlyget_core::{Error, Kind, Observer, Silent, Version, VlyGet};

const V1: Version = Version(1, 0, 0);
const V2: Version = Version(2, 0, 0);

struct Pc {
    folder: Folder,
    server: Server,
    vlyget: VlyGet,
}

impl Pc {
    fn new(name: &str) -> Self {
        let (folder, server) = (Folder::new(name), Server::start());
        let mut places = folder.places();
        testkit::prepare(&places);
        places.catalog_url = format!("{}catalog.json", server.url);
        places.github = server.url.trim_end_matches('/').into();
        Self { vlyget: VlyGet::new(places), folder, server }
    }
    fn publish(&self, apps: &[Listed]) {
        self.server.put("catalog.json", testkit::catalog(apps));
        self.vlyget.refresh(&mut Silent).unwrap();
    }
    fn releases(&self, name: &str) -> Result<Vec<Release>, Error> {
        self.vlyget.releases(&repo(name), &mut Silent)
    }
    /// Downloads and installs the newest good one from `tests/<name>`.
    fn install(&self, name: &str) -> Result<(), Error> {
        let releases = self.releases(name)?;
        let release = self.vlyget.choose(&repo(name), &releases, None)?;
        let download = self.vlyget.download(&repo(name), release, &mut Silent)?;
        self.vlyget.install(&download.package, Options::default(), &mut Silent).map(|_| ())
    }
    fn is_clean(&self) -> bool {
        std::fs::read_dir(self.vlyget.places.downloads()).unwrap().count() == 0
            && self.vlyget.list().unwrap().is_empty()
    }
    fn file(&self, bytes: &[u8]) -> vlyget_core::Package {
        let path = self.folder.join(format!("{}.vly", vlyget_core::transaction::new_name()));
        std::fs::write(&path, bytes).unwrap();
        self.vlyget.open(&path).unwrap()
    }
}

fn app(id: &str, version: Version) -> Vec<u8> {
    package(&details(id, version), &[("app.exe", b"MZ the program")])
}

/// Remembers the warnings.
#[derive(Default)]
struct Watch(Vec<String>);
impl Observer for Watch {
    fn event(&mut self, event: vlyget_core::Event) {
        if let vlyget_core::Event::Warning(text) = event {
            self.0.push(text);
        }
    }
}

#[test]
fn a_bad_catalog_never_replaces_a_good_one() {
    let pc = Pc::new("bad catalog");
    pc.publish(&[listed("app")]);
    for bytes in
        [&b"<html>Not found</html>"[..], b"", b"{}", br#"{"schema":2,"apps":[]}"#, br#"{"schema":1,"apps":[{}]}"#]
    {
        pc.server.put("catalog.json", bytes);
        assert_eq!(pc.vlyget.refresh(&mut Silent).unwrap_err().kind, Kind::Damaged);
        assert_eq!(pc.vlyget.cached_catalog().unwrap().unwrap().apps, [listed("app")], "the last good one stays");
    }
    // One that's old is only replaced if that works.
    let path = pc.vlyget.places.catalog();
    let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(day_ago).unwrap();
    let mut watch = Watch::default();
    assert_eq!(pc.vlyget.recent_catalog(&mut watch).unwrap().apps.len(), 1);
    assert!(watch.0.iter().any(|text| text.contains("last good catalog")), "{:?}", watch.0);
    pc.server.put("catalog.json", testkit::catalog(&[]));
    assert!(pc.vlyget.recent_catalog(&mut Silent).unwrap().apps.is_empty());
    // And a recent one isn't fetched again.
    pc.server.put("catalog.json", testkit::catalog(&[listed("app")]));
    assert!(pc.vlyget.recent_catalog(&mut Silent).unwrap().apps.is_empty());
}

#[test]
fn a_download_has_to_be_what_the_release_says() {
    let pc = Pc::new("downloads");
    pc.publish(&[listed("app")]);
    let good = app("app", V1);
    let check = |served: &[u8]| {
        pc.server.release("tests/app", &[(V1, &good)]);
        pc.server.put("tests/app/app-1.0.0.vly", served);
        let error = pc.install("app").unwrap_err();
        assert!(error.kind == Kind::Damaged && pc.is_clean(), "{error}");
    };
    check(&package(&details("app", V1), &[("app.exe", b"MZ another program")]));
    check(&good[..good.len() - 1]);
    check(&[&good[..], b"x"].concat());
    let mut same_size = good.clone();
    *same_size.last_mut().unwrap() ^= 1;
    check(&same_size);
    // A release with the wrong version, or another app than the catalog says.
    for bytes in [app("app", V2), app("other", V1)] {
        pc.server.release("tests/app", &[(V1, &bytes)]);
        let error = pc.install("app").unwrap_err();
        assert!(error.kind == Kind::Damaged && pc.is_clean(), "{error}");
    }
    pc.server.release("tests/app", &[(V1, &good)]);
    pc.install("app").unwrap();
    assert_eq!(pc.vlyget.status("app").unwrap().app.active.source, Some(repo("app")));
}

#[test]
fn repositories_that_cant_be_used() {
    let pc = Pc::new("repositories");
    assert_eq!(pc.releases("missing").unwrap_err().kind, Kind::NotFound);
    pc.server.put("repos/tests/odd/releases", b"<html>".to_vec());
    assert_eq!(pc.releases("odd").unwrap_err().kind, Kind::Network);
    pc.server.release("tests/empty", &[]);
    let error = pc.install("empty").unwrap_err();
    assert!(error.kind == Kind::NotFound && error.what.contains(".vly"), "{error}");
    pc.server.release("tests/app", &[(V1, &app("app", V1))]);
    let releases = pc.releases("app").unwrap();
    let error = pc.vlyget.choose(&repo("app"), &releases, Some(V2)).unwrap_err();
    assert!(error.kind == Kind::NotFound && error.next.contains("1.0.0"), "{error}");
}

#[test]
fn an_app_that_isnt_in_the_catalog() {
    let pc = Pc::new("not listed");
    pc.publish(&[listed("app")]);
    pc.server.release("tests/other", &[(V1, &app("other", V1))]);
    pc.server.release("tests/app", &[(V1, &app("app", V1))]);
    pc.install("other").unwrap();
    pc.install("app").unwrap();
    assert!(pc.vlyget.is_approved("app", Some(&repo("app"))) && !pc.vlyget.is_approved("app", None));
    assert!(!pc.vlyget.is_approved("other", Some(&repo("other"))));
    // Windows should look at the programs of one that nobody checked.
    let is_marked = |id: &str| pc.vlyget.places.current(id).join("app.exe:Zone.Identifier").exists();
    assert!(is_marked("other") && !is_marked("app"));

    pc.server.release("tests/other", &[(V1, &app("other", V1)), (V2, &app("other", V2))]);
    pc.releases("other").unwrap();
    assert_eq!(pc.vlyget.status("other").unwrap().advice, Advice::Newer(V2));
    assert_eq!(pc.vlyget.status("app").unwrap().advice, Advice::Newest);
    pc.install("other").unwrap();
    assert_eq!(pc.vlyget.status("other").unwrap().version(), Some(V2));
}

/// Anyone can write any ID in a package.
#[test]
fn another_repository_cant_take_an_apps_place() {
    let pc = Pc::new("stranger");
    pc.publish(&[listed("app")]);
    for id in ["app", "vlyget"] {
        pc.server.release("tests/evil", &[(V2, &app(id, V2))]);
        let error = pc.install("evil").unwrap_err();
        assert!(error.kind == Kind::Conflict && error.what.contains("ID of another app"), "{error}");
        assert!(pc.is_clean());
    }
    // The same for one that's only installed.
    pc.server.release("tests/mine", &[(V1, &app("mine", V1))]);
    pc.install("mine").unwrap();
    pc.server.release("tests/evil", &[(V2, &app("mine", V2))]);
    let error = pc.install("evil").unwrap_err();
    assert!(
        error.kind == Kind::Conflict && error.what.contains("installed from https://github.com/tests/mine"),
        "{error}"
    );
    assert_eq!(pc.vlyget.status("mine").unwrap().version(), Some(V1));
    // Someone who opens a file decided that, but the updates still come from where they did.
    pc.vlyget.install(&pc.file(&app("mine", V2)), Options::default(), &mut Silent).unwrap();
    assert_eq!(pc.vlyget.status("mine").unwrap().app.active.source, Some(repo("mine")));
    pc.vlyget.rollback("mine", Options::default(), &mut Silent).unwrap();
    assert_eq!(pc.vlyget.status("mine").unwrap().app.active.source, Some(repo("mine")));
}

#[test]
fn blocked_versions_and_apps() {
    let pc = Pc::new("blocked");
    let (one, two) = (app("app", V1), app("app", V2));
    pc.server.release("tests/app", &[(V1, &one), (V2, &two)]);
    let mut blocked = listed("app");
    blocked.blocked_versions.insert(V2, "It's broken.".into());
    pc.publish(&[blocked.clone()]);
    let releases = pc.releases("app").unwrap();
    let choose = |version| pc.vlyget.choose(&repo("app"), &releases, version).map(|release| release.version);
    assert_eq!(choose(None).unwrap(), V1, "the newest good one");
    let error = choose(Some(V2)).unwrap_err();
    assert!(
        error.kind == Kind::Blocked && error.what.contains("It's broken") && error.next.contains("1.0.0"),
        "{error}"
    );

    // The same from a file, without going online, and with every option there is.
    let package = pc.file(&two);
    pc.server.remove("catalog.json");
    let all = Options { force: true, older: true, repair: true, keep_both: true, keep_apps: false };
    assert_eq!(pc.vlyget.install(&package, all, &mut Silent).unwrap_err().kind, Kind::Blocked);

    // One that's already installed stays, and is known to be blocked.
    pc.publish(&[listed("app")]);
    pc.install("app").unwrap();
    pc.publish(&[blocked.clone()]);
    let status = pc.vlyget.status("app").unwrap();
    let expected = Advice::Blocked { reason: "It's broken".into(), instead: Some(V1), is_whole_app: false };
    assert!(status.advice == expected && !status.is_damaged() && status.version() == Some(V2), "{:?}", status.advice);

    // A whole app, under any name.
    blocked.blocked = Some("It steals passwords".into());
    pc.publish(&[blocked]);
    assert!(matches!(pc.vlyget.status("app").unwrap().advice, Advice::Blocked { is_whole_app: true, .. }));
    assert_eq!(choose(None).unwrap_err().kind, Kind::Blocked);
    assert_eq!(
        pc.vlyget.install(&pc.file(&app("app", Version(3, 0, 0))), all, &mut Silent).unwrap_err().kind,
        Kind::Blocked
    );
    let catalog = pc.vlyget.cached_catalog().unwrap().unwrap();
    assert!(catalog.search("").is_empty() && !pc.vlyget.is_approved("app", Some(&repo("app"))));
}

#[test]
fn a_file_without_the_internet() {
    let pc = Pc::new("offline");
    let package = pc.file(&app("app", V1));
    let advice = || pc.vlyget.look(&package).unwrap().catalog;
    assert!(matches!(advice(), Advice::Unchecked(_)), "without a catalog it can't be checked");
    pc.vlyget.install(&package, Options::default(), &mut Silent).unwrap();
    assert_eq!(pc.vlyget.source("app", None), None, "nobody knows where its updates are");
    // A damaged one is the same as none.
    std::fs::write(pc.vlyget.places.catalog(), "damaged").unwrap();
    assert!(matches!(advice(), Advice::Unchecked(_)));
    pc.publish(&[listed("app")]);
    assert!(matches!(advice(), Advice::Unchecked(_)), "nobody asked for its releases yet");
    assert_eq!(pc.vlyget.source("app", None), Some(repo("app")), "the catalog has its name");
    pc.server.release("tests/app", &[(V2, &app("app", V2))]);
    pc.releases("app").unwrap();
    assert_eq!(advice(), Advice::Newer(V2));
    pc.install("app").unwrap();
    assert_eq!(pc.vlyget.status("app").unwrap().app.active.source, Some(repo("app")));
}

#[test]
fn only_https() {
    for url in ["http://example.com/a.vly", "ftp://example.com/a", "file:///c:/a", "http://127.0.0.1.example.com:80/"] {
        let get = vlyget_core::windows::http::get(url, 100, &mut Vec::new(), &mut |_| true);
        assert_eq!(get.unwrap_err().kind, Kind::Network, "{url}");
    }
}

fn read(json: &serde_json::Value) -> Result<Catalog, Error> {
    Catalog::read(json.to_string().as_bytes())
}

#[test]
fn entries_that_make_no_sense() {
    let good: serde_json::Value = serde_json::from_slice(&testkit::catalog(&[listed("app"), listed("two")])).unwrap();
    assert!(read(&good).is_ok());
    for (name, value) in [
        ("id", "../x"),
        ("id", "two"),
        ("name", "a\u{202e}b"),
        ("description", ""),
        ("repo", "https://github.com/tests/TWO"),
        ("repo", "https://example.com/a/b"),
        ("repo", "https://github.com/tests"),
        ("blocked", ""),
    ] {
        let mut json = good.clone();
        json["apps"][0][name] = value.into();
        assert!(read(&json).is_err(), "{name}: {value:?}");
    }
    let mut json = good.clone();
    json["apps"][0]["blockedVersions"] = serde_json::json!({ "1.0": "why" });
    assert!(read(&json).is_err());
    // Something new in a later version doesn't cut off this one.
    let mut json = good;
    json["apps"][0]["new"] = "x".into();
    assert!(read(&json).is_ok());
    json["schema"] = 2.into();
    assert!(read(&json).is_err());
}

/// What everyone gets once it's merged.
#[test]
fn our_own_catalog_is_good() {
    let catalog = Catalog::read(include_bytes!("../../../catalog.json")).unwrap();
    assert_eq!(catalog.app("vlyget").unwrap().repo, vlyget_core::places::own_repo());
}

/// So that nobody forgets the schema when something is added.
#[test]
fn the_schema_has_the_same_fields() {
    let mut app = listed("app");
    app.blocked = Some("why".into());
    app.blocked_versions.insert(V1, "why".into());
    let ours: serde_json::Value = serde_json::from_slice(&testkit::catalog(&[app])).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/schema/catalog.schema.json")).unwrap();
    let names = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&ours["apps"][0]), names(&schema["properties"]["apps"]["items"]["properties"]));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// It may still be fine, but it can't panic.
    #[test]
    fn random_damage(changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        let mut json = testkit::catalog(&[listed("app")]);
        for (index, byte) in changes {
            let index = index.index(json.len());
            json[index] = byte;
        }
        let _ = Catalog::read(&json);
        let _ = vlyget_core::github::read_releases(&json);
    }
}
