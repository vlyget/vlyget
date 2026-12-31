//! Files that aren't what they say. None of these may get anything onto the PC.

use proptest::prelude::*;
use vlyget_core::testkit::{Folder, details, header, package, seal};
use vlyget_core::{Kind, Package, Silent, Version};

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
    let result = Package::open(&path).and_then(|package| package.unpack(&to, &mut Silent));
    let outside: Vec<_> = std::fs::read_dir(&*folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(outside.iter().all(|name| name == "a.vly" || name == "to"), "{outside:?}");
    result.err()
}

fn is_damaged_file(bytes: &[u8]) -> bool {
    problem(bytes).is_some_and(|error| error.kind == Kind::Damaged)
}

/// A package with whatever is wrong with its header.
fn with_header(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
    let mut json = serde_json::to_value(header).unwrap();
    change(&mut json);
    seal(json.to_string().as_bytes(), &packed)
}

#[test]
fn a_good_one_unpacks() {
    let folder = Folder::new("good");
    let path = folder.join("a b ü.vly");
    std::fs::write(&path, good()).unwrap();
    std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let package = Package::open(&path).unwrap();
    assert!(package.header.name == "Dummy app" && package.source.is_none());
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
    // The copy that's kept for going back is still a download too.
    package.copy_to(&folder.join("kept.vly")).unwrap();
    let zone = std::fs::read_to_string(folder.join("kept.vly:Zone.Identifier")).unwrap();
    assert!(zone.contains("ZoneId=3"));
}

#[test]
fn every_changed_byte_is_noticed() {
    let good = good();
    for index in 0..good.len() {
        let mut bytes = good.clone();
        bytes[index] ^= 1;
        assert!(is_damaged_file(&bytes), "byte {index}");
    }
}

#[test]
fn a_missing_end_is_noticed() {
    let good = good();
    for length in 0..good.len() {
        assert!(is_damaged_file(&good[..length]), "{length} bytes");
    }
    assert!(is_damaged_file(&[good, vec![0]].concat()), "and so is something extra");
}

#[test]
fn an_unknown_format_is_refused() {
    let mut bytes = good();
    bytes[6] = 2;
    let error = problem(&bytes).unwrap();
    assert!(error.what.contains("format version 2"), "{error}");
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
        assert!(is_damaged_file(&bytes), "{path}");
    }
}

#[test]
fn sizes_that_are_too_large() {
    assert!(is_damaged_file(&with_header(|json| json["files"][0]["size"] = u64::MAX.into())));
    assert!(is_damaged_file(&with_header(|json| json["files"][0]["packed"] = u64::MAX.into())));
    assert!(is_damaged_file(&with_header(|json| json["files"][0]["size"] = (-1).into())));
    let many = |json: &mut serde_json::Value| {
        let file = json["files"][1].clone();
        json["files"].as_array_mut().unwrap().extend((0..4096).map(|index| {
            let mut file = file.clone();
            file["path"] = format!("{index}").into();
            file
        }));
    };
    assert!(is_damaged_file(&with_header(many)));
    // A header that says it's 4 GB doesn't get that much memory.
    let mut bytes = good();
    bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(is_damaged_file(&bytes));
}

#[test]
fn a_small_file_that_unpacks_to_a_huge_one() {
    let huge = vec![0; 200 << 20];
    let packed = vlyget_core::package::pack(&huge).unwrap();
    assert!(packed.len() < 100_000);
    let (header, _) = header(&details("app", Version(1, 0, 0)), &[("app.exe", b"small")]);
    let mut json = serde_json::to_value(header).unwrap();
    json["files"][0]["packed"] = packed.len().into();
    let bytes = seal(json.to_string().as_bytes(), &[packed]);

    let folder = Folder::new("huge");
    std::fs::write(folder.join("a.vly"), bytes).unwrap();
    let package = Package::open(&folder.join("a.vly")).unwrap();
    assert_eq!(package.unpack(&folder.join("to"), &mut Silent).unwrap_err().kind, Kind::Damaged);
    assert!(std::fs::metadata(folder.join("to/app.exe")).unwrap().len() <= 5, "it stopped as soon as it was too much");
}

#[test]
fn compressed_data_that_isnt_what_the_header_says() {
    let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
    let json = serde_json::to_value(&header).unwrap();
    let build = |json: &serde_json::Value, files: &[Vec<u8>]| seal(json.to_string().as_bytes(), files);
    // Two files that changed places.
    let mut swapped = json.clone();
    let sizes = [&json["files"][1]["packed"], &json["files"][0]["packed"]];
    (swapped["files"][0]["packed"], swapped["files"][1]["packed"]) = (sizes[0].clone(), sizes[1].clone());
    assert!(is_damaged_file(&build(&swapped, &[packed[1].clone(), packed[0].clone()])));
    // Something after a file, within its own part.
    let mut longer = json.clone();
    longer["files"][0]["packed"] = (packed[0].len() + 3).into();
    assert!(is_damaged_file(&build(&longer, &[[&packed[0][..], b"abc"].concat(), packed[1].clone()])));
    // Not compressed data at all.
    let mut other = json;
    other["files"][0]["packed"] = 4.into();
    assert!(is_damaged_file(&build(&other, &[b"nope".to_vec(), packed[1].clone()])));
}

#[test]
fn a_header_from_the_future_or_with_something_unknown() {
    assert!(is_damaged_file(&with_header(|json| json["schema"] = 2.into())));
    assert!(is_damaged_file(&with_header(|json| json["installScript"] = "x.ps1".into())));
    assert!(is_damaged_file(&with_header(|json| json["setup"]["environment"] = serde_json::json!({}))));
    assert!(is_damaged_file(&with_header(|json| json["run"] = "other.exe".into())));
    assert!(is_damaged_file(&seal(b"not json", &[])));
    assert!(is_damaged_file(&seal(&[b'['; 100_000], &[])), "deep nesting");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn random_bytes(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        prop_assert!(is_damaged_file(&bytes));
        prop_assert!(is_damaged_file(&[&b"VLYPKG\x01\x00"[..], &bytes].concat()));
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
        prop_assert!(is_damaged_file(&bytes));
    }

    /// With the right checksum, so that the damage gets to the JSON parser.
    #[test]
    fn random_headers(changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8)) {
        let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
        let mut json = serde_json::to_vec(&header).unwrap();
        for (index, byte) in changes {
            let index = index.index(json.len());
            json[index] = byte;
        }
        // It may still be fine, for example if only the description changed. It just can't panic or
        // write somewhere else, which `problem` checks.
        problem(&seal(&json, &packed));
    }

    #[test]
    fn random_compressed_data(noise in prop::collection::vec(any::<u8>(), 1..300)) {
        let (header, packed) = header(&details("app", Version(1, 0, 0)), FILES);
        let mut json = serde_json::to_value(header).unwrap();
        let data = [&packed[0][..4], &noise].concat();
        json["files"][0]["packed"] = data.len().into();
        prop_assert!(is_damaged_file(&seal(json.to_string().as_bytes(), &[data, packed[1].clone()])));
    }
}
