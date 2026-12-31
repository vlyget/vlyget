//! Files that aren't what they say. None of these may get anything onto the PC.

use proptest::prelude::*;
use vlyget_core::testkit::{
    self, CATALOG_KEY, Folder, PACKAGE_KEY, SECOND_PACKAGE_KEY, details, header, package, seal,
};
use vlyget_core::trust::{Purpose, Trust};
use vlyget_core::{Kind, Package, Silent, Version, envelope};

const FILES: &[(&str, &[u8])] =
    &[("app.exe", b"MZ the program"), ("data/Größe 日本.txt", b"some text some text some text")];

fn good() -> Vec<u8> {
    package(&details("app", Version(1, 0, 0)), FILES)
}

/// Opens and unpacks it, as installing would. Gives back what went wrong.
fn problem(bytes: &[u8]) -> Option<vlyget_core::Error> {
    let folder = Folder::new("package");
    let path = folder.join("a.vly");
    std::fs::write(&path, bytes).unwrap();
    let to = folder.join("to");
    let result = Package::open(&path, &Trust::built_in()).and_then(|package| package.unpack(&to, &mut Silent));
    let outside: Vec<_> = std::fs::read_dir(&*folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(outside.iter().all(|name| name == "a.vly" || name == "to"), "{outside:?}");
    result.err()
}

fn is_untrusted(bytes: &[u8]) -> bool {
    problem(bytes).is_some_and(|error| error.kind == Kind::Untrusted)
}

/// A signed package with whatever is wrong with its header.
fn with_header(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
    let mut json = serde_json::to_value(header).unwrap();
    change(&mut json);
    seal(json.to_string().as_bytes(), &packed, &PACKAGE_KEY)
}

#[test]
fn a_good_one_unpacks() {
    let folder = Folder::new("good");
    let path = folder.join("a b ü.vly");
    std::fs::write(&path, good()).unwrap();
    std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let package = Package::open(&path, &Trust::built_in()).unwrap();
    assert_eq!((package.header.name.as_str(), package.signed_by.as_str()), ("Dummy app", "TEST"));
    let to = folder.join("to");
    package.unpack(&to, &mut Silent).unwrap();
    for (name, bytes) in FILES {
        let file = to.join(name);
        assert_eq!(std::fs::read(&file).unwrap(), *bytes);
        let zone = std::fs::read_to_string(format!("{}:Zone.Identifier", file.display())).unwrap();
        assert!(zone.contains("ZoneId=3"), "Windows still has to know that it's a download");
    }
    assert!(package.unpack(&to, &mut Silent).is_err(), "it never writes over something");
    let mut asked = 0;
    package
        .check_while(&mut || {
            asked += 1;
            true
        })
        .unwrap();
    for stop_at in 1..=asked {
        let mut count = 0;
        let error = package
            .check_while(&mut || {
                count += 1;
                count < stop_at
            })
            .unwrap_err();
        assert!(error.kind == Kind::Cancelled && count == stop_at, "{error}");
    }
    assert!(problem(&seal_with(&SECOND_PACKAGE_KEY)).is_none(), "there can be more than one key");
}

fn seal_with(key: &[u8; 32]) -> Vec<u8> {
    let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
    seal(&serde_json::to_vec(&header).unwrap(), &packed, key)
}

#[test]
fn every_changed_byte_is_noticed() {
    let good = good();
    for index in 0..good.len() {
        let mut bytes = good.clone();
        bytes[index] ^= 1;
        assert!(is_untrusted(&bytes), "byte {index}");
    }
}

#[test]
fn a_missing_end_is_noticed() {
    let good = good();
    for length in 0..good.len() {
        assert!(is_untrusted(&good[..length]), "{length} bytes");
    }
    assert!(is_untrusted(&[good, vec![0]].concat()), "and so is something extra");
}

#[test]
fn only_package_keys_can_sign_a_package() {
    assert!(is_untrusted(&seal_with(&CATALOG_KEY)));
    let error = problem(&seal_with(&[7; 32])).unwrap();
    assert!(error.kind == Kind::Untrusted && error.what.contains("isn't signed with a key"), "{error}");
    // A package key that signed something as a catalog.
    let json = br#"{"schema":1}"#;
    let public = testkit::public(&PACKAGE_KEY);
    let bytes = envelope::seal(Purpose::Catalog, &public, json, |bytes| testkit::sign(&PACKAGE_KEY, bytes));
    assert!(is_untrusted(&bytes));
    assert!(envelope::open(&mut &bytes[..], Purpose::Catalog, &Trust::built_in()).is_err());
    // The other way round, with the magic changed so that it looks right.
    let bytes = envelope::seal(Purpose::Catalog, &testkit::public(&CATALOG_KEY), json, |bytes| {
        testkit::sign(&CATALOG_KEY, bytes)
    });
    assert!(envelope::open(&mut &bytes[..], Purpose::Catalog, &Trust::built_in()).is_ok());
    assert!(is_untrusted(&[b"VLYPKG", &bytes[6..]].concat()));
}

#[test]
fn an_unknown_format_is_refused() {
    let mut bytes = good();
    bytes[6] = 2;
    let error = problem(&bytes).unwrap();
    assert!(error.what.contains("format version 2"), "{error}");
}

#[test]
fn nothing_is_told_about_a_file_that_isnt_trusted() {
    let error = problem(&seal_with(&[7; 32])).unwrap().to_string();
    assert!(!error.contains("Dummy"), "{error}");
}

#[test]
fn unsafe_paths() {
    for path in [
        "../evil.exe",
        "/evil",
        "C:/evil",
        "a/../../evil",
        "app.exe:hidden",
        "NUL",
        "com1.txt",
        "a\\b",
        "APP.EXE",
        "app.exe/x",
        ".vlyget/x",
        ".VLYGET/x",
        "a.",
    ] {
        let bytes = with_header(|json| json["files"][1]["path"] = path.into());
        assert!(is_untrusted(&bytes), "{path}");
    }
}

#[test]
fn sizes_that_are_too_large() {
    assert!(is_untrusted(&with_header(|json| json["files"][0]["size"] = u64::MAX.into())));
    assert!(is_untrusted(&with_header(|json| json["files"][0]["packed"] = u64::MAX.into())));
    assert!(is_untrusted(&with_header(|json| json["files"][0]["size"] = (-1).into())));
    let many = |json: &mut serde_json::Value| {
        let file = json["files"][1].clone();
        json["files"].as_array_mut().unwrap().extend((0..4096).map(|index| {
            let mut file = file.clone();
            file["path"] = format!("{index}").into();
            file
        }));
    };
    assert!(is_untrusted(&with_header(many)));
    // A header that says it's 4 GB doesn't get that much memory.
    let mut bytes = good();
    bytes[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(is_untrusted(&bytes));
}

#[test]
fn a_small_file_that_unpacks_to_a_huge_one() {
    let huge = vec![0; 200 << 20];
    let packed = vlyget_core::package::pack(&huge).unwrap();
    assert!(packed.len() < 100_000);
    let (header, _) = header(&details("app", Version(1, 0, 0)), &[("app.exe", b"small")]);
    let mut json = serde_json::to_value(header).unwrap();
    json["files"][0]["packed"] = packed.len().into();
    let bytes = seal(json.to_string().as_bytes(), &[packed], &PACKAGE_KEY);

    let folder = Folder::new("huge");
    std::fs::write(folder.join("a.vly"), bytes).unwrap();
    let package = Package::open(&folder.join("a.vly"), &Trust::built_in()).unwrap();
    assert_eq!(package.unpack(&folder.join("to"), &mut Silent).unwrap_err().kind, Kind::Untrusted);
    assert!(std::fs::metadata(folder.join("to/app.exe")).unwrap().len() <= 5, "it stopped as soon as it was too much");
}

#[test]
fn compressed_data_that_isnt_what_the_header_says() {
    let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
    let json = serde_json::to_value(&header).unwrap();
    let build = |json: &serde_json::Value, files: &[Vec<u8>]| seal(json.to_string().as_bytes(), files, &PACKAGE_KEY);
    // Two files that changed places.
    let mut swapped = json.clone();
    let sizes = [&json["files"][1]["packed"], &json["files"][0]["packed"]];
    (swapped["files"][0]["packed"], swapped["files"][1]["packed"]) = (sizes[0].clone(), sizes[1].clone());
    assert!(is_untrusted(&build(&swapped, &[packed[1].clone(), packed[0].clone()])));
    // Something after a file, within its own part.
    let mut longer = json.clone();
    longer["files"][0]["packed"] = (packed[0].len() + 3).into();
    assert!(is_untrusted(&build(&longer, &[[&packed[0][..], b"abc"].concat(), packed[1].clone()])));
    // Not compressed data at all.
    let mut other = json;
    other["files"][0]["packed"] = 4.into();
    assert!(is_untrusted(&build(&other, &[b"nope".to_vec(), packed[1].clone()])));
}

#[test]
fn a_header_from_the_future_or_with_something_unknown() {
    assert!(is_untrusted(&with_header(|json| json["schema"] = 2.into())));
    assert!(is_untrusted(&with_header(|json| json["installScript"] = "x.ps1".into())));
    assert!(is_untrusted(&with_header(|json| json["setup"]["environment"] = serde_json::json!({}))));
    assert!(is_untrusted(&with_header(|json| json["run"] = "other.exe".into())));
    assert!(is_untrusted(&seal(b"not json", &[], &PACKAGE_KEY)));
    assert!(is_untrusted(&seal(&[b'['; 100_000], &[], &PACKAGE_KEY)), "deep nesting");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        prop_assert!(is_untrusted(&bytes));
        prop_assert!(is_untrusted(&[&b"VLYPKG\x01\x00"[..], &bytes].concat()));
    }

    #[test]
    fn random_damage(changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..20), cut in any::<prop::sample::Index>(), is_cut: bool) {
        let good = good();
        let mut bytes = good.clone();
        for (index, byte) in changes {
            let index = index.index(bytes.len());
            bytes[index] = byte;
        }
        if is_cut {
            bytes.truncate(cut.index(bytes.len()));
        }
        prop_assume!(bytes != good);
        prop_assert!(is_untrusted(&bytes));
    }

    /// Signed, so that the damage gets past the signature and to the JSON parser.
    #[test]
    fn random_damage_that_is_signed(changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
        let mut json = serde_json::to_vec(&header).unwrap();
        for (index, byte) in changes {
            let index = index.index(json.len());
            json[index] = byte;
        }
        // It may still be fine, for example if only the description changed. It just can't panic or
        // write somewhere else, which `problem` checks.
        problem(&seal(&json, &packed, &PACKAGE_KEY));
    }

    #[test]
    fn random_compressed_data(noise in prop::collection::vec(any::<u8>(), 1..300)) {
        let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
        let mut json = serde_json::to_value(header).unwrap();
        let data = [&packed[0][..4], &noise].concat();
        json["files"][0]["packed"] = data.len().into();
        prop_assert!(is_untrusted(&seal(json.to_string().as_bytes(), &[data, packed[1].clone()], &PACKAGE_KEY)));
    }
}
