//! Catalogs and downloads that aren't what they should be, and working without the internet.

use proptest::prelude::*;
use vlyget_core::catalog::{Advice, Catalog, Listed};
use vlyget_core::install::Options;
use vlyget_core::testkit::{self, CATALOG_KEY, Folder, PACKAGE_KEY, Server, details, listed, package, sign_catalog};
use vlyget_core::trust::Trust;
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
        places.catalog_url = format!("{}catalog.vlycat", server.url);
        Self { vlyget: VlyGet::new(places), folder, server }
    }
    fn publish(&self, catalog: &Catalog) {
        self.server.put("catalog.vlycat", sign_catalog(catalog, &CATALOG_KEY));
    }
    fn refresh(&self) -> Result<u64, Error> {
        self.vlyget.refresh(&mut Silent).map(|cached| cached.catalog.serial)
    }
    fn serial(&self) -> u64 {
        self.vlyget.cached_catalog().unwrap().unwrap().catalog.serial
    }
    /// Downloads and installs the newest one in `app`.
    fn install(&self, app: &Listed) -> Result<(), Error> {
        let download = self.vlyget.download(app, &app.versions[0], &mut Silent)?;
        self.vlyget.install(&download.package, Options::default(), &mut Silent).map(|_| ())
    }
    /// Nothing is left of a download, whatever happened.
    fn is_clean(&self) -> bool {
        std::fs::read_dir(self.vlyget.places.downloads()).unwrap().count() == 0
            && self.vlyget.list().unwrap().is_empty()
    }
}

fn app(id: &str, version: Version) -> Vec<u8> {
    package(&details(id, version), &[("app.exe", b"MZ the program")])
}

#[test]
fn it_only_goes_forward() {
    let pc = Pc::new("serial");
    let first = testkit::catalog(5, 30, vec![]);
    let catalog = |serial| Catalog { serial, ..first.clone() };
    pc.publish(&catalog(5));
    assert_eq!(pc.refresh().unwrap(), 5);
    assert_eq!(pc.refresh().unwrap(), 5, "the same one again is fine");
    pc.publish(&catalog(4));
    assert_eq!(pc.refresh().unwrap_err().kind, Kind::Untrusted);
    pc.publish(&testkit::catalog(5, 60, vec![]));
    assert_eq!(pc.refresh().unwrap_err().kind, Kind::Untrusted, "another one with the same number");
    assert_eq!(pc.serial(), 5);

    // Deleting one of the two files doesn't help an older one either.
    pc.publish(&catalog(4));
    std::fs::remove_file(pc.vlyget.places.catalog()).unwrap();
    assert!(pc.refresh().is_err());
    pc.publish(&catalog(5));
    pc.refresh().unwrap();
    pc.publish(&catalog(4));
    std::fs::write(pc.vlyget.places.catalog_state(), "damaged").unwrap();
    assert!(pc.refresh().is_err());
    pc.publish(&catalog(6));
    assert_eq!(pc.refresh().unwrap(), 6);
}

#[test]
fn a_catalog_that_isnt_trusted() {
    let pc = Pc::new("catalog key");
    let catalog = testkit::catalog(1, 30, vec![]);
    let good = sign_catalog(&catalog, &CATALOG_KEY);
    for index in 0..good.len() {
        let mut bytes = good.clone();
        bytes[index] ^= 1;
        assert_eq!(Catalog::open(&bytes, &Trust::built_in()).unwrap_err().kind, Kind::Untrusted, "byte {index}");
    }
    pc.server.put("catalog.vlycat", good.clone());
    pc.refresh().unwrap();
    let newer = testkit::catalog(2, 30, vec![]);
    for bytes in [
        sign_catalog(&newer, &PACKAGE_KEY),
        sign_catalog(&newer, &[7; 32]),
        good[..good.len() - 1].to_vec(),
        [&good[..], b"x"].concat(),
        app("app", V1),
        b"<html>Not found</html>".to_vec(),
    ] {
        pc.server.put("catalog.vlycat", bytes);
        assert_eq!(pc.refresh().unwrap_err().kind, Kind::Untrusted);
        assert_eq!(pc.serial(), 1, "the last good one stays");
    }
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
fn an_expired_catalog_still_works() {
    let pc = Pc::new("expired");
    let bytes = app("app", V1);
    let url = pc.server.put("app.vly", bytes.clone());
    let list = listed("app", &[(V1, &url, &bytes, None)]);
    pc.publish(&testkit::catalog(1, -1, vec![list.clone()]));
    let mut watch = Watch::default();
    pc.vlyget.recent_catalog(&mut watch).unwrap();
    assert!(watch.0.iter().any(|text| text.contains("expired")), "{:?}", watch.0);
    assert!(matches!(pc.vlyget.advice("app", V1), Advice::Unchecked(_)), "it can't say that this is the newest");
    pc.install(&list).unwrap();
    // What it does say still counts.
    assert_eq!(pc.vlyget.advice("app", Version(0, 9, 0)), Advice::Newer(V1));
}

#[test]
fn both_checks_have_to_pass() {
    let pc = Pc::new("both");
    let good = app("app", V1);
    let check = |bytes: &[u8], listed: Listed| {
        pc.server.put("app.vly", bytes);
        let error = pc.install(&listed).unwrap_err();
        assert!(error.kind == Kind::Untrusted && pc.is_clean(), "{error}");
    };
    let url = pc.server.put("app.vly", good.clone());
    let entry = |bytes: &[u8]| listed("app", &[(V1, &url, bytes, None)]);

    // The catalog agrees, but the package isn't signed by a package key.
    let (header, files) = testkit::header(&details("app", V1), &[("app.exe", b"MZ the program")]);
    let header = serde_json::to_vec(&header).unwrap();
    for key in [&CATALOG_KEY, &[7; 32]] {
        let bytes = testkit::seal(&header, &files, key);
        check(&bytes, entry(&bytes));
    }
    // The package is signed, but isn't the one in the catalog.
    let other = package(&details("app", V1), &[("app.exe", b"MZ another program")]);
    check(&other, entry(&good));
    let mut wrong_hash = entry(&good);
    wrong_hash.versions[0].sha256 = "0".repeat(64);
    check(&good, wrong_hash);
    for size in [good.len() as u64 - 1, good.len() as u64 + 1] {
        let mut wrong_size = entry(&good);
        wrong_size.versions[0].size = size;
        check(&good, wrong_size);
    }
    // Another app or version, under this name.
    for bytes in [app("other", V1), app("app", V2)] {
        check(&bytes, entry(&bytes));
    }
    pc.server.put("app.vly", good.clone());
    pc.install(&entry(&good)).unwrap();
}

#[test]
fn withdrawn_versions() {
    let pc = Pc::new("withdrawn");
    let (one, two) = (app("app", V1), app("app", V2));
    let urls = [pc.server.put("1.vly", one.clone()), pc.server.put("2.vly", two.clone())];
    let list = |withdrawn| listed("app", &[(V1, &urls[0], &one, None), (V2, &urls[1], &two, withdrawn)]);
    pc.publish(&testkit::catalog(1, 30, vec![list(Some("It's broken"))]));
    pc.refresh().unwrap();
    let error = pc.install(&list(Some("It's broken"))).unwrap_err();
    assert!(error.kind == Kind::Withdrawn && error.what.contains("It's broken") && error.next.contains("1.0.0"));

    // The same from a file, without going online, and with every option there is.
    let path = pc.folder.join("two.vly");
    std::fs::write(&path, &two).unwrap();
    let package = pc.vlyget.open(&path).unwrap();
    pc.server.remove("catalog.vlycat");
    let all = Options { force: true, older: true, repair: true, keep_both: true, keep_apps: false };
    assert_eq!(pc.vlyget.install(&package, all, &mut Silent).unwrap_err().kind, Kind::Withdrawn);

    // One that's already installed stays, and is known to be withdrawn.
    pc.publish(&testkit::catalog(2, 30, vec![list(None)]));
    pc.refresh().unwrap();
    pc.vlyget.install(&package, Options::default(), &mut Silent).unwrap();
    pc.publish(&testkit::catalog(3, 30, vec![list(Some("It's broken"))]));
    pc.refresh().unwrap();
    let status = pc.vlyget.status("app").unwrap();
    assert_eq!(status.advice, Advice::Withdrawn { reason: "It's broken".into(), instead: Some(V1) });
    assert!(!status.is_damaged() && status.version() == Some(V2));
}

#[test]
fn a_file_without_the_internet() {
    let pc = Pc::new("offline");
    pc.server.remove("catalog.vlycat");
    let path = pc.folder.join("one.vly");
    std::fs::write(&path, app("app", V1)).unwrap();
    let package = pc.vlyget.open(&path).unwrap();
    let look = pc.vlyget.look(&package.header).unwrap();
    assert!(matches!(look.catalog, Advice::Unchecked(_)), "without a catalog it can't be checked");
    pc.vlyget.install(&package, Options::default(), &mut Silent).unwrap();
    // A damaged one is the same as none.
    std::fs::write(pc.vlyget.places.catalog(), "damaged").unwrap();
    assert!(matches!(pc.vlyget.look(&package.header).unwrap().catalog, Advice::Unchecked(_)));
    pc.publish(&testkit::catalog(1, 30, vec![listed("app", &[(V2, "https://example.com/2.vly", b"x", None)])]));
    pc.refresh().unwrap();
    pc.server.remove("catalog.vlycat");
    assert_eq!(pc.vlyget.look(&package.header).unwrap().catalog, Advice::Newer(V2));
}

#[test]
fn only_https() {
    for url in ["http://example.com/a.vly", "ftp://example.com/a", "file:///c:/a", "http://127.0.0.1.example.com:80/"] {
        let bytes = sign_catalog(&testkit::catalog(1, 30, vec![listed("app", &[(V1, url, b"x", None)])]), &CATALOG_KEY);
        assert!(Catalog::open(&bytes, &Trust::built_in()).is_err(), "{url}");
        let get = vlyget_core::windows::http::get(url, 100, &mut Vec::new(), &mut |_| true);
        assert_eq!(get.unwrap_err().kind, Kind::Network, "{url}");
    }
}

#[test]
fn entries_that_make_no_sense() {
    let url = "https://example.com/1.vly";
    let good = listed("app", &[(V1, url, b"x", None), (V2, url, b"y", None)]);
    let is_fine = |apps: Vec<Listed>| testkit::catalog(1, 30, apps).check().is_ok();
    assert!(is_fine(vec![good.clone()]));
    assert!(!is_fine(vec![good.clone(), good.clone()]), "twice");
    let change = |change: &dyn Fn(&mut Listed)| {
        let mut app = good.clone();
        change(&mut app);
        is_fine(vec![app])
    };
    assert!(!change(&|app| app.latest = Some(V1)));
    assert!(!change(&|app| app.latest = None));
    assert!(!change(&|app| app.versions.reverse()));
    assert!(!change(&|app| app.versions.clear()));
    assert!(!change(&|app| app.versions[0].withdrawn = Some("why".into())), "the newest one is still that");
    assert!(!change(&|app| app.id = "../x".into()));
    assert!(!change(&|app| app.name = "a\u{202e}b".into()));
    // Something new in a later version doesn't cut off this one.
    let mut json = serde_json::to_value(testkit::catalog(1, 30, vec![good])).unwrap();
    json["apps"][0]["new"] = "x".into();
    let key = testkit::public(&CATALOG_KEY);
    let seal = |json: &serde_json::Value| {
        let sign = |bytes: &[u8]| testkit::sign(&CATALOG_KEY, bytes);
        vlyget_core::envelope::seal(vlyget_core::trust::Purpose::Catalog, &key, json.to_string().as_bytes(), sign)
    };
    assert!(Catalog::open(&seal(&json), &Trust::built_in()).is_ok());
    json["schema"] = 2.into();
    assert!(Catalog::open(&seal(&json), &Trust::built_in()).is_err());
}

/// So that nobody forgets the schema when something is added.
#[test]
fn the_schema_has_the_same_fields() {
    let mut app = listed("app", &[(V1, "https://example.com/1.vly", b"x", Some("why"))]);
    let url = "https://example.com/1.exe".to_string();
    app.versions[0].exe = Some(vlyget_core::catalog::Program { url, size: 1, sha256: "ab".repeat(32) });
    let ours = serde_json::to_value(testkit::catalog(1, 30, vec![app])).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/schema/catalog.schema.json")).unwrap();
    let same = |ours: &serde_json::Value, schema: &serde_json::Value| {
        let names = |value: &serde_json::Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(ours), names(&schema["properties"]));
    };
    same(&ours, &schema);
    let app = &schema["properties"]["apps"]["items"];
    same(&ours["apps"][0], app);
    let release = &app["properties"]["versions"]["items"];
    same(&ours["apps"][0]["versions"][0], release);
    same(&ours["apps"][0]["versions"][0]["exe"], &release["properties"]["exe"]);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn random_catalogs(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        prop_assert!(Catalog::open(&bytes, &Trust::built_in()).is_err());
        prop_assert!(Catalog::open(&[&b"VLYCAT\x01\x00"[..], &bytes].concat(), &Trust::built_in()).is_err());
    }

    /// Signed, so that the damage gets to the parser. It may still be fine, but it can't panic.
    #[test]
    fn random_damage_that_is_signed(changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        let app = listed("app", &[(V1, "https://example.com/1.vly", b"x", None)]);
        let mut json = serde_json::to_vec(&testkit::catalog(1, 30, vec![app])).unwrap();
        for (index, byte) in changes {
            let index = index.index(json.len());
            json[index] = byte;
        }
        let key = testkit::public(&CATALOG_KEY);
        let sign = |bytes: &[u8]| testkit::sign(&CATALOG_KEY, bytes);
        let bytes = vlyget_core::envelope::seal(vlyget_core::trust::Purpose::Catalog, &key, &json, sign);
        let _ = Catalog::open(&bytes, &Trust::built_in());
    }
}
