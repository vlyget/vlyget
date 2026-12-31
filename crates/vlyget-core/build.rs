//! Refuses to make a release that trusts a test key.

const TEST_KEYS: &str = "test-keys.txt";
const TRUSTED_KEYS: &str = "trusted-keys.txt";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={TEST_KEYS}");
    println!("cargo:rerun-if-changed={TRUSTED_KEYS}");
    let keys = |file: &str| -> Vec<String> {
        let text = std::fs::read_to_string(file).unwrap_or_else(|error| panic!("{file}: {error}"));
        let lines = text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#'));
        lines.map(|line| line.split_whitespace().nth(1).unwrap_or_default().to_lowercase()).collect()
    };
    let (test, trusted) = (keys(TEST_KEYS), keys(TRUSTED_KEYS));
    assert!(!trusted.iter().any(|key| test.contains(key)), "{TRUSTED_KEYS} has a test key in it");

    let is_release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    if is_release && std::env::var_os("CARGO_FEATURE_TEST_HOOKS").is_some() {
        panic!("a release can't have the test-hooks feature, because that trusts the test keys");
    }
    if is_release && trusted.is_empty() {
        println!("cargo:warning={TRUSTED_KEYS} is empty, so this VlyGet can't install anything. See docs/keys.md.");
    }
}
